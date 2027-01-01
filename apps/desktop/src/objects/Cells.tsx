/** The parts of a place that are changed where they stand, in every view of an object. */

import type { MouseEvent, ReactNode } from "react";
import type { KnownView } from "../protocolTools";
import { TextBox } from "../TextBox";
import {
  type Cell,
  canWrite,
  fieldName,
  hasLength,
  offsetText,
  type Place,
  typeText,
} from "./model";

/** Which place is chosen and what is being changed. All views of an object share one. */
export interface Hand {
  picked: string | null;
  editing: { key: string; cell: Cell; column: number } | null;
  known: KnownView | undefined;
  onPick: (key: string | null) => void;
  /** `column`: of the object whose value it is, where several are compared. */
  onEdit: (key: string, cell: Cell, column?: number) => void;
  onDone: () => void;
  onSave: (place: Place, cell: Cell, text: string) => void;
  onOpen: (place: Place) => void;
  onMenu: (event: MouseEvent, key: string | undefined, row: Element | null) => void;
}

/** One cell. A double click changes it. */
function Editable(props: {
  hand: Hand;
  place: Place;
  cell: Cell;
  column?: number;
  className?: string;
  title?: string;
  /** What to start typing from. */
  start: string;
  label: string;
  can?: boolean;
  box?: (done: () => void) => ReactNode;
  children: ReactNode;
}) {
  const { hand, place, cell, column = 0, can = true } = props;
  const { editing } = hand;
  const isEdited = editing?.key === place.key && editing.cell === cell && editing.column === column;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: commands do the same by keyboard
    <span
      className={props.className}
      title={props.title}
      onDoubleClick={(event) => {
        event.stopPropagation();
        if (!can || isEdited) return;
        hand.onPick(place.key);
        hand.onEdit(place.key, cell, column);
      }}
    >
      {!isEdited
        ? props.children
        : (props.box?.(hand.onDone) ?? (
            <TextBox
              label={props.label}
              start={props.start}
              onSave={(text) => hand.onSave(place, cell, text)}
              onCancel={hand.onDone}
            />
          ))}
    </span>
  );
}

interface CellProps {
  hand: Hand;
  place: Place;
}

export const OffsetCell = ({ hand, place }: CellProps) => (
  <Editable
    {...{ hand, place }}
    cell="offset"
    label="Offset of the field"
    className="mono dim"
    start={offsetText(place.first.offset)}
  >
    {offsetText(place.line.offset)}
  </Editable>
);

/** `shown`: where the name is written another way than the field has it. */
export const NameCell = ({ hand, place, shown }: CellProps & { shown?: ReactNode }) => (
  <Editable
    {...{ hand, place }}
    cell="name"
    label="Name of the field"
    className="name"
    title={place.line.name || "Double click to name it"}
    start={fieldName(place)}
  >
    {shown ?? place.line.name}
  </Editable>
);

/** What no structure has as its name. */
const POINTS = ">";
/** A kind, or behind an arrow the structure that a pointer leads to: empty for a new one. */
export const pointsTo = (choice: string) =>
  choice.startsWith(POINTS) ? choice.slice(POINTS.length) : null;

export function TypeCell({ hand, place }: CellProps) {
  const { line } = place;
  const kinds = hand.known?.kinds ?? [];
  const now = line.kind === "Pointer" && line.typeName ? `${POINTS}${line.typeName}` : line.kind;
  const isThere =
    kinds.some((k) => k.name === now) ||
    hand.known?.types.some((t) => `${POINTS}${t.name}` === now);
  return (
    <span className="kind">
      <Editable
        {...{ hand, place }}
        cell="type"
        label="Type of the field"
        start=""
        box={(done) => (
          <select
            aria-label="Type of the field"
            // biome-ignore lint/a11y/noAutofocus: it was just asked for
            autoFocus
            value={now}
            onBlur={done}
            onKeyDown={(e) => e.key === "Escape" && done()}
            onChange={(e) => hand.onSave(place, "type", e.target.value)}
          >
            {!isThere && <option value={now}>{typeText(line)}</option>}
            {kinds.map((k) => (
              <option key={k.name} value={k.name}>
                {k.name}
              </option>
            ))}
            <optgroup label="Pointer to">
              <option value={POINTS}>A new structure</option>
              {hand.known?.types.map((t) => (
                <option key={t.id} value={`${POINTS}${t.name}`}>
                  {t.name}
                </option>
              ))}
            </optgroup>
          </select>
        )}
      >
        {typeText(line)}
      </Editable>
      {hasLength(line.kind) && hand.editing?.cell !== "type" && (
        <Editable
          {...{ hand, place }}
          cell="length"
          label="Length in bytes"
          title="Length in bytes"
          start={String(line.size)}
        >
          {" "}
          ({line.size})
        </Editable>
      )}
    </span>
  );
}

export function ValueCell(
  props: CellProps & { column?: number; className?: string; shown?: ReactNode },
) {
  const { hand, place, column = 0 } = props;
  const value = place.line.values[column];
  const isPointer = column === 0 && place.line.leads !== null;
  return (
    <Editable
      {...{ hand, place, column }}
      cell="value"
      label="Value of the place"
      can={value != null && place.address !== null && canWrite(place.line.kind)}
      className={["mono", "value", isPointer && "pointer", props.className]
        .filter(Boolean)
        .join(" ")}
      title={value ?? (place.address ? "Cannot be read" : undefined)}
      start={value ?? ""}
    >
      {props.shown ?? value ?? (place.address ? "??" : "")}
    </Editable>
  );
}

/** Goes to the object that a place holds or points to. */
export const OpenButton = ({ hand, place }: CellProps) =>
  place.into && (
    <button
      type="button"
      className="go-in"
      tabIndex={-1}
      title={`Open ${place.into.type ?? "what it points to"} (Ctrl+Enter)`}
      aria-label="Open the object there"
      onClick={() => hand.onOpen(place)}
    >
      →
    </button>
  );
