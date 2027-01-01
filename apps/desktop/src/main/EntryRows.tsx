import { type CSSProperties, type HTMLAttributes, useState } from "react";
import { type Act, ask, openWindow } from "../engine";
import { goTo } from "../go";
import type { Edit, EntryRow, GroupEdit, GroupRow, Notation } from "../protocol";
import { hasLength, isBits, KindSelect, kindName, notationsOf, styleName } from "../values";

export type Field = Exclude<Edit["field"], "notation" | "style" | "hideWhenOff">;

/** What every row of the table takes: selecting, and being dragged. */
interface RowProps {
  selected: boolean;
  /** The level of the line to light, if this row belongs with the chosen one. */
  lit?: number;
  onSelect: (how: { shiftKey: boolean; ctrlKey: boolean }) => void;
  /** Whether what is dragged would be dropped on it. */
  drop?: boolean;
  /** Handlers of dragging and dropping. */
  drag: HTMLAttributes<HTMLTableRowElement>;
  act: Act;
}

const indent = (depth: number, { lit }: RowProps) =>
  ({ "--depth": depth, "--lit": lit }) as CSSProperties;

/** A click on the row, but not on what is in it that works by itself. */
function rowClick(props: RowProps) {
  return (e: React.MouseEvent) => {
    const on = e.target as HTMLElement;
    if (!on.closest("input, select, button")) props.onSelect(e);
  };
}

const rowClass = (props: RowProps, own = "") =>
  [
    own,
    props.lit !== undefined && "family",
    props.selected && "selected",
    props.drop && "drop-into",
  ]
    .filter(Boolean)
    .join(" ") || undefined;

export function GroupLine(
  props: RowProps & {
    group: GroupRow;
    editing: boolean;
    onEdit: () => void;
    onDone: () => void;
  },
) {
  const { group, act } = props;
  const edit = (to: GroupEdit) => act(ask({ type: "editGroup", id: group.id, edit: to }));
  return (
    <tr
      data-id={group.id}
      className={rowClass(props, "group")}
      onClick={rowClick(props)}
      {...props.drag}
    >
      <td>
        <input
          type="checkbox"
          aria-label="Turn group on or off"
          title={
            group.note
              ? `Scry cannot use this (${group.note}). It is saved as it was`
              : group.togglesEntries
                ? undefined
                : "Only marks the group: its entries stay as they are"
          }
          disabled={group.note !== null}
          checked={group.state === "on"}
          ref={(box) => {
            if (box) box.indeterminate = group.state === "some";
          }}
          onChange={() =>
            act(ask({ type: "setFrozen", id: group.id, frozen: group.state !== "on" }))
          }
        />
      </td>
      <td className="description" style={indent(group.depth, props)} onDoubleClick={props.onEdit}>
        {props.editing ? (
          <TextBox
            start={group.description}
            onSave={(to) => {
              props.onDone();
              edit({ field: "description", to });
            }}
            onCancel={props.onDone}
          />
        ) : (
          <>
            {group.description || <span className="dim">No description</span>}
            {(group.note === null || group.count > 0) && !(group.script && group.count === 0) && (
              <span className="dim"> ({group.count})</span>
            )}
          </>
        )}
      </td>
      <td
        className="dim"
        onDoubleClick={() => group.script && goTo({ page: "scripts", id: group.id })}
      >
        {group.turning !== null ? `${Math.round(group.turning * 100)}%` : group.script && "Script"}
      </td>
      <td className="dim">{group.note}</td>
      <td
        className="dim"
        title={group.passesValues ? "Double click to set one value for all entries" : undefined}
        onDoubleClick={() =>
          group.passesValues && act(openWindow({ type: "values", ids: [group.id] }))
        }
      />
    </tr>
  );
}

export function EntryLine(
  props: RowProps & {
    entry: EntryRow;
    editing: Field | null;
    onEdit: (field: Field) => void;
    onDone: () => void;
  },
) {
  const { entry, editing, onEdit, onDone, act } = props;
  const save = (edit: Edit) => {
    onDone();
    act(ask({ type: "editEntry", id: entry.id, edit }));
  };

  const cell = (
    field: "description" | "address" | "value",
    text: string,
    title?: string,
    shown: React.ReactNode = text || <span className="dim">No description</span>,
    className: string = field,
    open: () => void = () => onEdit(field),
  ) => (
    <td
      className={className}
      style={field === "description" ? indent(entry.depth, props) : undefined}
      title={title}
      onDoubleClick={open}
    >
      {editing === field ? (
        <TextBox start={text} onSave={(to) => save({ field, to })} onCancel={onDone} />
      ) : (
        shown
      )}
    </td>
  );
  /** Where the value is, as a number. What it is found by is on hover, and in the editors. */
  const addressCell = () => {
    const pointer = entry.offsets.length > 0;
    const why = pointer
      ? "a pointer on it cannot be read, or is null"
      : /^[+-]/.test(entry.base)
        ? "it is relative to the entry it is in, which has no address"
        : "its module is not loaded";
    const title = [
      `${pointer ? "Pointer: " : ""}${entry.place}`,
      !entry.address && `No address: ${why}`,
    ];
    const look = entry.address ? [pointer && "pointer"] : ["broken"];
    return cell(
      "address",
      entry.place,
      title.filter(Boolean).join("\n"),
      entry.address ?? entry.place,
      ["address", ...look].filter(Boolean).join(" "),
      // A path is too long to change in its cell.
      pointer ? () => act(openWindow({ type: "path", id: entry.id })) : undefined,
    );
  };
  return (
    <tr data-id={entry.id} className={rowClass(props)} onClick={rowClick(props)} {...props.drag}>
      <td>
        <input
          type="checkbox"
          aria-label="Freeze value"
          checked={entry.frozen}
          onChange={(e) => act(ask({ type: "setFrozen", id: entry.id, frozen: e.target.checked }))}
        />
      </td>
      {cell("description", entry.description)}
      {addressCell()}
      <td onDoubleClick={() => onEdit("kind")}>
        {editing === "kind" ? (
          <KindSelect
            autoFocus
            value={entry.kind}
            onCancel={onDone}
            onChange={(to) => save({ field: "kind", to })}
            onShowAs={
              notationsOf(entry.kind).length > 0
                ? (to) => save({ field: "notation", to })
                : undefined
            }
          />
        ) : editing === "length" ? (
          <TextBox
            start={String(entry.length)}
            onSave={(to) => save({ field: "length", to: Number(to) })}
            onCancel={onDone}
          />
        ) : (
          kindName(entry.kind) + notationName(entry) + styleName(entry.kind, entry.style)
        )}
        {hasLength(entry.kind) && editing === null && (
          // biome-ignore lint/a11y/noStaticElementInteractions: "Edit length" does it by keyboard
          <span
            className="dim"
            title="Length in bytes"
            onDoubleClick={(e) => {
              e.stopPropagation();
              onEdit("length");
            }}
          >
            {" "}
            ({entry.length})
          </span>
        )}
      </td>
      {cell("value", entry.value ?? "??")}
    </tr>
  );
}

/** What to add to the type of an entry that is not shown as usual. */
const notationName = ({ kind, notation }: { kind: EntryRow["kind"]; notation: Notation }) =>
  notationsOf(kind).length > 0 && notation !== (isBits(kind) ? "unsigned" : "signed")
    ? `, ${notation}`
    : "";

/** Enter keeps the text, Escape or leaving drops it. */
function TextBox(props: { start: string; onSave: (text: string) => void; onCancel: () => void }) {
  const [text, setText] = useState(props.start === "??" ? "" : props.start);
  return (
    <input
      // biome-ignore lint/a11y/noAutofocus: it was just asked for
      autoFocus
      spellCheck={false}
      value={text}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter") props.onSave(text);
        if (e.key === "Escape") props.onCancel();
      }}
      onBlur={props.onCancel}
    />
  );
}
