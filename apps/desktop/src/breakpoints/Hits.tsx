import { Headings, useColumns } from "../Headings";
import { openContextMenu } from "../openContextMenu";
import type { TouchRow } from "../protocol";
import { whereOf } from "./selection";

export const REPLACE = "Replace found instruction with nothing";
export const OPEN = "Show selected hit in code";

/** The instructions that a watch found, most often first. */
export function Hits(props: {
  hits: TouchRow[];
  active: boolean;
  picked: string | undefined;
  onPick: (next: string) => void;
  onShowCode: (address: string) => void;
}) {
  const { hits, active, picked, onPick, onShowCode } = props;
  const columns = useColumns("hit-table", [60, 260]);
  if (hits.length === 0) {
    return (
      <p className="empty">
        {active ? "Nothing yet. Make the value change in the program." : "Nothing was found."}
      </p>
    );
  }
  return (
    <div className="fill hits" style={columns.style}>
      <div className="column-head hit">
        <Headings names={["Times", "Where", "Instruction"]} of={columns} cell="span" />
      </div>
      {hits.map((hit) => (
        <button
          type="button"
          key={hit.next}
          className={hit.next === picked ? "hit selected" : "hit"}
          aria-pressed={hit.next === picked}
          onClick={() => onPick(hit.next)}
          onDoubleClick={() => onShowCode(hit.instruction?.address ?? hit.next)}
          onContextMenu={(event) => {
            onPick(hit.next);
            openContextMenu(event, [
              ["Show in code", OPEN],
              ["Replace with nothing", REPLACE],
            ]);
          }}
        >
          <span className="dim">{hit.count.toLocaleString()}</span>
          <span>{whereOf(hit)}</span>
          <span>{hit.instruction?.text ?? "just before this address"}</span>
        </button>
      ))}
    </div>
  );
}
