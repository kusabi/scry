/** The view JSON of an object. */

import { createPortal } from "react-dom";
import { useCommands } from "../commands";
import type { Act } from "../engine";
import { List } from "../List";
import { type Hand, NameCell, ValueCell } from "./Cells";
import { Fold } from "./FieldsView";
import { jsonLines, written } from "./json";
import type { TreeRow } from "./model";

export function JsonView(props: {
  rows: TreeRow[];
  hand: Hand;
  slot: HTMLElement | null;
  act: Act;
  onTurn: (row: TreeRow) => void;
  /** Opens all that is closed, one level deep. */
  onOpenAll: () => void;
  onCloseAll: () => void;
  empty: string;
}) {
  const { rows, hand, act, onTurn } = props;
  const lines = rows.length > 0 ? jsonLines(rows) : [];
  const picked = lines.findIndex((l) => l.row && l.row.key === hand.picked);
  const copy = (from: number) => act(navigator.clipboard.writeText(written(lines, from)));
  useCommands(
    "json",
    [
      { name: "Copy object as JSON", disabled: lines.length === 0, run: () => copy(0) },
      { name: "Copy place as JSON", disabled: picked < 0, run: () => copy(picked) },
    ],
    "data",
  );
  return (
    <>
      {props.slot &&
        createPortal(
          <>
            <button type="button" title="Only the object itself" onClick={props.onCloseAll}>
              Close all
            </button>
            <button
              type="button"
              title="Opens all that is closed, one level deep"
              disabled={!rows.some((r) => r.canOpen && !r.isOpen)}
              onClick={props.onOpenAll}
            >
              Open next level
            </button>
            <button type="button" disabled={lines.length === 0} onClick={() => copy(0)}>
              Copy
            </button>
          </>,
          props.slot,
        )}
      <List
        label="The object as JSON"
        count={lines.length}
        at={(at) => lines[at]}
        keyOf={(_, at) => at}
        isPicked={(line) => line.row !== null && line.row.key === hand.picked}
        onPick={(line) => hand.onPick(line.row?.key ?? null)}
        onKey={(event, at) => {
          const row = lines[at]?.row;
          const wish = { ArrowRight: true, ArrowLeft: false }[event.key];
          if (wish === undefined || !row?.canOpen || row.isOpen === wish) return false;
          onTurn(row);
          return true;
        }}
        onMenu={(event, line, element) => hand.onMenu(event, line?.row?.key, element)}
        classOf={() => "json"}
        empty={props.empty}
      >
        {(line) => {
          const { row } = line;
          const place = row?.place;
          const text = <span className={line.tone}>{line.text}</span>;
          return (
            <span className="into mono" style={{ "--depth": line.depth } as React.CSSProperties}>
              {row?.canOpen ? (
                <Fold open={row.isOpen} label={`Inside ${row.name}`} onClick={() => onTurn(row)} />
              ) : (
                <span className="chevron" />
              )}
              {line.name !== null && (
                <>
                  {place ? (
                    <NameCell {...{ hand, place }} shown={JSON.stringify(line.name)} />
                  ) : (
                    <span className="name">{JSON.stringify(line.name)}</span>
                  )}
                  <span className="dim">:&nbsp;</span>
                </>
              )}
              {place && line.tone !== "bracket" ? (
                <ValueCell {...{ hand, place }} className={line.tone} shown={line.text} />
              ) : (
                text
              )}
              {line.comma && <span className="dim">,</span>}
              {row?.canOpen && !row.isOpen && place && (
                <small>&nbsp;&nbsp;{place.line.typeName}</small>
              )}
            </span>
          );
        }}
      </List>
    </>
  );
}
