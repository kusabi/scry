/** The places of one object, or of several side by side. */

import type { CSSProperties, MouseEvent } from "react";
import { Headings, useColumns } from "../Headings";
import { List } from "../List";
import type { ObjectColumn, ObjectLine, ObjectView } from "../protocolTools";
import { offsetText } from "./model";

export const differs = (view: ObjectView, line: ObjectLine) =>
  new Set(line.values.filter((_, i) => view.columns[i]?.address)).size > 1;

const typeText = (line: ObjectLine) =>
  line.typeName
    ? line.kind === "Pointer"
      ? `${line.typeName} *`
      : line.typeName
    : line.kind === "String" || line.kind === "Array of byte"
      ? `${line.kind} [${line.size}]`
      : line.kind;

export function Places(props: {
  lines: ObjectLine[];
  view: ObjectView | undefined;
  /** The offset of the chosen place. */
  picked: number | null;
  /** Objects beside each other, not one. */
  compare: boolean;
  onPick: (line: ObjectLine) => void;
  onOpen: (line: ObjectLine) => void;
  onMenu: (event: MouseEvent, line: ObjectLine | undefined, row: Element | null) => void;
  onRemoveColumn: (at: number) => void;
  empty: string;
}) {
  const { lines, view, compare } = props;
  const columns = useColumns("places", [64, 150, 110]);
  const many = useColumns("compared", [64, 120]);
  const count = view?.columns.length ?? 1;
  const style = compare
    ? ({
        "--columns": `${many.widths.map((w) => `${w}px`).join(" ")} repeat(${count}, minmax(0, 1fr))`,
      } as CSSProperties)
    : columns.style;
  const title = (column: ObjectColumn, at: number) => (
    <span key={`${column.way}/${at}`} className="compared mono" title={column.way}>
      <span>{column.address ?? column.way}</span>
      {at > 0 && (
        <button
          type="button"
          aria-label={`Take ${column.way} away`}
          title="Take it away"
          onClick={() => props.onRemoveColumn(at)}
        >
          ×
        </button>
      )}
    </span>
  );
  return (
    <>
      <div className="row head" style={style}>
        {compare ? (
          <>
            <Headings names={["Offset", "Name"]} of={many} cell="span" />
            {view?.columns.map(title)}
          </>
        ) : (
          <Headings names={["Offset", "Name", "Type", "Value"]} of={columns} cell="span" />
        )}
      </div>
      <List
        label="Places of the object"
        count={lines.length}
        at={(row) => lines[row]}
        keyOf={(line) => `${line.offset}/${line.field}`}
        isPicked={(line) => line.offset === props.picked}
        onPick={props.onPick}
        onOpen={props.onOpen}
        onMenu={props.onMenu}
        classOf={(line) => (line.field === null ? "place guessed" : "place")}
        style={style}
        empty={props.empty}
      >
        {(line) => (
          <>
            <span className="mono">{offsetText(line.offset)}</span>
            <span title={line.name}>{line.name}</span>
            {compare ? (
              line.values.map((value, at) => (
                <span
                  key={at}
                  className={at > 0 && value !== line.values[0] ? "mono differs" : "mono"}
                  title={value ?? "Cannot be read"}
                >
                  {value ?? "??"}
                </span>
              ))
            ) : (
              <>
                <span className="kind">{typeText(line)}</span>
                <span
                  className={line.leads === null ? "mono" : "mono pointer"}
                  title={line.values[0] ?? undefined}
                >
                  {line.values[0] ?? (view?.columns[0]?.address ? "??" : "")}
                </span>
              </>
            )}
          </>
        )}
      </List>
    </>
  );
}
