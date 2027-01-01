/** The view Table of an object: one line for each place, alone or beside others of its kind. */

import { type CSSProperties, useState } from "react";
import { createPortal } from "react-dom";
import { onEnter, Switch } from "../Field";
import { Headings, useColumns } from "../Headings";
import { List } from "../List";
import type { GlobalRow, ObjectColumn, ObjectView } from "../protocolTools";
import { type Hand, NameCell, OffsetCell, OpenButton, TypeCell, ValueCell } from "./Cells";
import type { Place } from "./model";

/** As many as the engine compares. */
const MOST_COLUMNS = 8;

/** An object beside the one that is open. `group`: 0 for A, 1 for B. */
export interface Other {
  way: string;
  group: number;
}
export interface Comparing {
  on: boolean;
  others: Other[];
}

const SHOWS = [
  ["all", "All places"],
  ["different", "Different"],
  ["telling", "Tells A from B"],
  ["changed", "Changed since Remember"],
] as const;
type Show = (typeof SHOWS)[number][0];

/** The same in all of A, the same in all of B, but not between them. */
export function tells(values: (string | null | undefined)[], groups: number[]) {
  const of = (group: number) => new Set(values.filter((_, i) => groups[i] === group));
  const [a, b] = [of(0), of(1)];
  return a.size === 1 && b.size === 1 && [...a][0] !== [...b][0];
}

export function Places(props: {
  places: Place[];
  view: ObjectView | undefined;
  hand: Hand;
  /** Where the controls of the view go. */
  slot: HTMLElement | null;
  size: string;
  onSize: (size: string) => void;
  comparing: Comparing;
  onComparing: (to: Comparing) => void;
  /** Other globals of the same structure. */
  same: GlobalRow[];
  empty: string;
}) {
  const { places, view, hand, slot, comparing, onComparing } = props;
  const { on, others } = comparing;
  const single = useColumns("places", [64, 130, 170, 130]);
  const many = useColumns("compared", [64, 130, 110]);
  const [show, setShow] = useState<Show>("all");
  /** What was in each object when it was remembered: by its address, then by offset. */
  const [before, setBefore] = useState<Map<string, Map<number, string | null>> | null>(null);

  const columns = view?.columns ?? [];
  const groups = [0, ...others.map((o) => o.group)];
  const changed = (place: Place, column: number) => {
    const was = before?.get(columns[column]?.address ?? "")?.get(place.line.offset);
    return was !== undefined && was !== place.line.values[column];
  };
  const differs = ({ line }: Place) =>
    new Set(line.values.filter((_, i) => columns[i]?.address)).size > 1;
  const fits = (place: Place) =>
    !on ||
    show === "all" ||
    (show === "different" && differs(place)) ||
    (show === "telling" && tells(place.line.values, groups)) ||
    (show === "changed" && columns.some((_, i) => changed(place, i)));
  const shown = places.filter(fits);
  const remember = () => {
    const all = columns.map((column, i) => {
      const values = places.map((p) => [p.line.offset, p.line.values[i] ?? null] as const);
      return [column.address ?? "", new Map(values)] as const;
    });
    setBefore(new Map(all));
    setShow("changed");
  };

  const style = on
    ? ({
        "--columns": `${many.widths.map((w) => `${w}px`).join(" ")} repeat(${Math.max(1, columns.length)}, minmax(0, 1fr))`,
      } as CSSProperties)
    : single.style;
  const title = (column: ObjectColumn, at: number) => (
    <span key={`${column.way}/${at}`} className="compared" title={column.way}>
      <button
        type="button"
        className={groups[at] ? "group b" : "group"}
        disabled={at === 0}
        title={at === 0 ? "The open object is in group A" : "Move to the other group"}
        onClick={() =>
          onComparing({
            on,
            others: others.map((o, i) => (i === at - 1 ? { ...o, group: 1 - o.group } : o)),
          })
        }
      >
        {groups[at] ? "B" : "A"}
      </button>
      <span className="mono">{column.way}</span>
      {at > 0 && (
        <button
          type="button"
          aria-label={`Take ${column.way} away`}
          title="Take it away"
          onClick={() => onComparing({ on, others: others.filter((_, i) => i !== at - 1) })}
        >
          ×
        </button>
      )}
    </span>
  );
  return (
    <>
      {slot &&
        createPortal(
          <>
            <Switch
              label="Compare"
              title="Beside other objects of its kind"
              on={on}
              onChange={(on) => onComparing({ on, others })}
            />
            <label className="inline">
              Bytes
              <input
                className="bytes"
                aria-label="Bytes to look at"
                placeholder={view ? String(view.size) : ""}
                value={props.size}
                onChange={(e) => props.onSize(e.target.value.replace(/\D/g, ""))}
              />
            </label>
          </>,
          slot,
        )}
      {on && (
        <div className="bar">
          <AddOther
            full={others.length >= MOST_COLUMNS - 1}
            same={props.same.filter((g) => !others.some((o) => o.way === g.way))}
            onAdd={(ways) => {
              const more = ways.map((way) => ({ way, group: 1 }));
              onComparing({ on, others: [...others, ...more].slice(0, MOST_COLUMNS - 1) });
            }}
          />
          <select
            aria-label="Places to show"
            value={show}
            onChange={(e) => setShow(e.target.value as Show)}
          >
            {SHOWS.map(([value, name]) => (
              <option key={value} value={value} disabled={value === "changed" && !before}>
                {name}
              </option>
            ))}
          </select>
          <button
            type="button"
            title="Keeps what the objects look like now, to see what changes"
            onClick={remember}
          >
            Remember
          </button>
        </div>
      )}
      <div className="row head" style={style}>
        {on ? (
          <>
            <Headings names={["Offset", "Name", "Type"]} of={many} cell="span" />
            {columns.map(title)}
          </>
        ) : (
          <Headings
            names={["Offset", "Address", "Name", "Type", "Value"]}
            of={single}
            cell="span"
          />
        )}
      </div>
      <List
        label="Places of the object"
        count={shown.length}
        at={(row) => shown[row]}
        keyOf={(place) => place.key}
        isPicked={(place) => place.key === hand.picked}
        onPick={(place) => hand.onPick(place.key)}
        onMenu={(event, place, row) => hand.onMenu(event, place?.key, row)}
        classOf={(place) => (place.line.field === null ? "place guessed" : "place")}
        style={style}
        empty={
          places.length === 0
            ? props.empty
            : show === "changed"
              ? "Nothing has changed since you pressed Remember."
              : "No place is like that."
        }
      >
        {(place) => (
          <>
            <OffsetCell {...{ hand, place }} />
            {!on && <span className="mono dim">{place.address}</span>}
            <NameCell {...{ hand, place }} />
            <TypeCell {...{ hand, place }} />
            {on ? (
              columns.map((column, at) => (
                <ValueCell
                  key={`${column.way}/${at}`}
                  {...{ hand, place }}
                  column={at}
                  className={
                    changed(place, at)
                      ? "moved"
                      : tells(place.line.values, groups)
                        ? "tells"
                        : differs(place)
                          ? "differs"
                          : undefined
                  }
                />
              ))
            ) : (
              <span className="last">
                <ValueCell {...{ hand, place }} />
                <OpenButton {...{ hand, place }} />
              </span>
            )}
          </>
        )}
      </List>
    </>
  );
}

function AddOther(props: { full: boolean; same: GlobalRow[]; onAdd: (ways: string[]) => void }) {
  const [text, setText] = useState("");
  const add = () => {
    if (props.full || !text.trim()) return;
    props.onAdd([text.trim()]);
    setText("");
  };
  return (
    <>
      <input
        className="mono"
        aria-label="Address of another object"
        placeholder="Address of another object"
        spellCheck={false}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => onEnter(e, add)}
      />
      <button type="button" disabled={props.full || !text.trim()} onClick={add}>
        Add
      </button>
      {props.same.length > 0 && (
        <button
          type="button"
          title="The other globals of this structure"
          disabled={props.full}
          onClick={() => props.onAdd(props.same.map((g) => g.way))}
        >
          Add globals
        </button>
      )}
    </>
  );
}
