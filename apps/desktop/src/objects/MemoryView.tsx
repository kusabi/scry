/** The view Memory of an object: its bytes, with a band of colour behind each place that has a name. */

import { createPortal } from "react-dom";
import { List } from "../List";
import { hexByte, showChar } from "../memory/format";
import { useBytes } from "../memory/useBytes";
import { type Hand, NameCell, OffsetCell, OpenButton, TypeCell, ValueCell } from "./Cells";
import { fieldName, offsetText, type Place } from "./model";

const PER_ROW = 16;
/** As many as there are colours in tokens.css. */
const BANDS = 6;

export function MemoryView(props: {
  /** Of the object. */
  address: string;
  size: number;
  places: Place[];
  shown: boolean;
  hand: Hand;
  slot: HTMLElement | null;
  typedSize: string;
  onSize: (size: string) => void;
}) {
  const { address, size, places, hand } = props;
  const { looked, problem } = useBytes(
    BigInt(`0x${address.replace(/^0x/i, "")}`),
    size,
    props.shown,
  );
  const owners: (Place | undefined)[] = new Array(size);
  const bands = new Map<number, number>();
  for (const place of places) {
    const { field, offset, size: length } = place.line;
    // One that has a name goes before a guess.
    for (let i = offset; i < Math.min(offset + length, size); i++) {
      if (!owners[i] || field !== null) owners[i] = place;
    }
    if (field !== null && !bands.has(field)) bands.set(field, bands.size % BANDS);
  }
  const picked = places.find((p) => p.key === hand.picked);
  const bandOf = (place: Place | undefined) =>
    place?.line.field == null ? undefined : bands.get(place.line.field);

  const cell = (at: number, text: boolean) => {
    const place = owners[at];
    const band = bandOf(place);
    const byte = looked?.bytes[at];
    const there = looked?.readable[at] === 1 && byte !== undefined;
    const classes = [
      band !== undefined && `band band-${band}`,
      place && place === picked && "selected",
      place && place.line.offset === at && "first",
      looked?.changed(looked.from + BigInt(at)) && "changed",
      (!there || (byte === 0 && band === undefined)) && "dim",
    ];
    return (
      // biome-ignore lint/a11y/noStaticElementInteractions: the list sees to keys
      // biome-ignore lint/a11y/useKeyWithClickEvents: same
      <span
        key={at}
        className={classes.filter(Boolean).join(" ")}
        data-place={place?.key}
        title={
          place &&
          `${place.line.name || "No name"}\n${place.line.kind} at ${offsetText(place.line.offset)}\n${place.line.values[0] ?? "??"}`
        }
        onClick={() => place && hand.onPick(place.key)}
        onDoubleClick={() => place && hand.onEdit(place.key, "value")}
      >
        {!there ? (text ? " " : "??") : text ? showChar(byte) : hexByte(byte)}
      </span>
    );
  };
  /** What has a name and is in this row: a list once. */
  const names = (from: number) => {
    const seen = new Set<number>();
    const out: Place[] = [];
    for (let at = from; at < Math.min(from + PER_ROW, size); at++) {
      const place = owners[at];
      if (place?.line.field == null || seen.has(place.line.field)) continue;
      seen.add(place.line.field);
      out.push(place);
    }
    return out;
  };
  const row = (at: number) => at * PER_ROW;
  return (
    <>
      {props.slot &&
        createPortal(
          <label className="inline">
            Bytes
            <input
              className="bytes"
              aria-label="Bytes to look at"
              placeholder={String(size)}
              value={props.typedSize}
              onChange={(e) => props.onSize(e.target.value.replace(/\D/g, ""))}
            />
          </label>,
          props.slot,
        )}
      <div className="row head bytes-row">
        <span>Offset</span>
        <span>Bytes</span>
        <span>Text</span>
        <span>Names</span>
      </div>
      <List
        label="Bytes of the object"
        count={Math.ceil(size / PER_ROW)}
        at={row}
        keyOf={(from) => from}
        isPicked={() => false}
        onPick={(from, _, how) => {
          // A click is on a byte, which sees to it.
          if (!("type" in how && how.type === "click")) hand.onPick(owners[from]?.key ?? null);
        }}
        onMenu={(event, _, element) => {
          const on = (event.target as Element).closest("[data-place]")?.getAttribute("data-place");
          const key = on ?? picked?.key;
          if (on) hand.onPick(on);
          hand.onMenu(event, key, element);
        }}
        classOf={() => "bytes-row"}
        empty={problem}
      >
        {(from) => (
          <>
            <span className="mono dim">{offsetText(from)}</span>
            <span className="mono bytes-of">
              {Array.from({ length: Math.min(PER_ROW, size - from) }, (_, i) =>
                cell(from + i, false),
              )}
            </span>
            <span className="mono text-of">
              {Array.from({ length: Math.min(PER_ROW, size - from) }, (_, i) =>
                cell(from + i, true),
              )}
            </span>
            <span className="names">
              {names(from).map((place) => (
                <button
                  key={place.key}
                  type="button"
                  tabIndex={-1}
                  data-place={place.key}
                  className={[
                    `chip band-${bandOf(place)}`,
                    place.first.offset < from && "goes-on",
                    picked && picked.line.field === place.line.field && "selected",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  onClick={() => hand.onPick(place.key)}
                  onDoubleClick={() => hand.onEdit(place.key, "name")}
                >
                  {place.first.offset < from && "… "}
                  {fieldName(place) || `+${offsetText(place.first.offset)}`}
                  {place.count > 1 && ` ×${place.count}`}
                </button>
              ))}
            </span>
          </>
        )}
      </List>
      <div className="place-strip">
        {picked ? (
          <>
            <OffsetCell hand={hand} place={picked} />
            <NameCell
              hand={hand}
              place={picked}
              shown={picked.line.name || <i className="dim">No name</i>}
            />
            <TypeCell hand={hand} place={picked} />
            <ValueCell hand={hand} place={picked} />
            <OpenButton hand={hand} place={picked} />
          </>
        ) : (
          <span className="dim">
            Click a byte to see what it belongs to, double click to change it
          </span>
        )}
      </div>
    </>
  );
}
