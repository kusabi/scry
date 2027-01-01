/** The view Fields of an object: what its structure has, and what is inside that, to unfold. */

import { createPortal } from "react-dom";
import { Headings, useColumns } from "../Headings";
import { List } from "../List";
import { type Hand, NameCell, OffsetCell, OpenButton, TypeCell, ValueCell } from "./Cells";
import { offsetText, type TreeRow } from "./model";

/** The mark of something that folds. */
export const Fold = (props: { open: boolean; label: string; onClick: () => void }) => (
  <button
    type="button"
    className={props.open ? "chevron open" : "chevron"}
    tabIndex={-1}
    aria-label={props.label}
    aria-expanded={props.open}
    onClick={props.onClick}
    onDoubleClick={(e) => e.stopPropagation()}
  >
    <svg viewBox="0 0 10 10" aria-hidden="true">
      <path d="M3 1.5 7 5 3 8.5" />
    </svg>
  </button>
);

export function FieldsView(props: {
  rows: TreeRow[];
  hand: Hand;
  slot: HTMLElement | null;
  onTurn: (row: TreeRow) => void;
  onAddField: () => void;
  empty: string;
}) {
  const { rows, hand, onTurn } = props;
  const columns = useColumns("fields", [240, 70, 160]);
  return (
    <>
      {props.slot &&
        createPortal(
          <button type="button" onClick={props.onAddField}>
            Add field
          </button>,
          props.slot,
        )}
      <div className="row head" style={columns.style}>
        <Headings names={["Name", "Offset", "Type", "Value"]} of={columns} cell="span" />
      </div>
      <List
        label="Fields of the object"
        count={rows.length}
        at={(at) => rows[at]}
        keyOf={(row) => row.key}
        isPicked={(row) => row.key === hand.picked}
        onPick={(row) => hand.onPick(row.key)}
        onOpen={(row) => !row.place && onTurn(row)}
        onKey={(event, at) => {
          const row = rows[at];
          const wish = { ArrowRight: true, ArrowLeft: false }[event.key];
          if (wish === undefined || !row?.canOpen || row.isOpen === wish) return false;
          onTurn(row);
          return true;
        }}
        onMenu={(event, row, element) => hand.onMenu(event, row?.key, element)}
        classOf={() => "place"}
        style={columns.style}
        empty={props.empty}
      >
        {(row) => {
          const { place, list } = row;
          const before = (
            <span className="into" style={{ "--depth": row.depth } as React.CSSProperties}>
              {row.canOpen ? (
                <Fold open={row.isOpen} label={`Inside ${row.name}`} onClick={() => onTurn(row)} />
              ) : (
                <span className="chevron" />
              )}
              {place ? <NameCell {...{ hand, place }} shown={row.name} /> : <span>{row.name}</span>}
            </span>
          );
          return place ? (
            <>
              {before}
              <OffsetCell {...{ hand, place }} />
              <TypeCell {...{ hand, place }} />
              <span className="last">
                <ValueCell {...{ hand, place }} />
                <OpenButton {...{ hand, place }} />
              </span>
            </>
          ) : (
            <>
              {before}
              <span className="mono dim">{offsetText(list?.offset ?? 0)}</span>
              <span className="kind">{list?.kind}</span>
              <span className="dim">{list?.count} of them</span>
            </>
          );
        }}
      </List>
    </>
  );
}
