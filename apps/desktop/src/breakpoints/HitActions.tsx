import { replaceWithNothing } from "../code/patching";
import { type Act, ask } from "../engine";
import { addToTable } from "../main/operands";
import type { TouchRow, TouchView } from "../protocol";
import { Action } from "./Action";
import { whereOf } from "./selection";

/** Everything known of a hit as text, for a note. */
function asText(hit: TouchRow, view: TouchView) {
  const registers = view.registers.general.map(
    (r) => `${r.name.padEnd(4)}${r.hex}  ${r.hint?.text ?? ""}`,
  );
  const stack = view.words.map(
    (w) => `+${w.offset.toString(16).toUpperCase().padEnd(4)}${w.value}  ${w.hint?.text ?? ""}`,
  );
  return [
    `${whereOf(hit)}  ${hit.instruction?.text ?? ""}  (${hit.count} times)`,
    "",
    ...registers,
    "",
    ...stack,
  ]
    .map((line) => line.trimEnd())
    .join("\n");
}

/** What can be done with a hit of a watch. */
export function HitActions(props: {
  hit: TouchRow;
  view: TouchView | null;
  act: Act;
  onShowCode: (address: string) => void;
  onShowMemory: (address: string) => void;
}) {
  const { hit, view, act, onShowCode, onShowMemory } = props;
  const { instruction } = hit;
  const where = whereOf(hit);
  const text = instruction?.text;
  const copy = (what: string) => act(navigator.clipboard.writeText(what));
  return (
    <>
      <div className="pane-head">
        <h2>This hit</h2>
        <span className="gap" />
        <small>{where}</small>
      </div>
      <div className="choices">
        <Action
          icon="code"
          name="Show in code"
          detail={text}
          onClick={() => onShowCode(instruction?.address ?? hit.next)}
        />
        <Action
          icon="memory"
          name="Open in memory"
          detail={text}
          disabled={!instruction}
          onClick={() => instruction && onShowMemory(instruction.address)}
        />
        <Action
          icon="watch"
          name="What this code accesses"
          detail="All addresses it reads or writes"
          disabled={!instruction}
          onClick={() => instruction && act(ask({ type: "collect", address: instruction.address }))}
        />
        <Action
          icon="find"
          name="Find code that uses it"
          detail="Calls and jumps to this line"
          disabled={!instruction}
          onClick={async () => {
            if (!instruction) return;
            const find = { kind: "uses", address: instruction.address } as const;
            if (await act(ask({ type: "findCode", find }))) onShowCode(instruction.address);
          }}
        />
        <Action
          icon="replace"
          name="Replace with nothing"
          detail="The program no longer does it"
          disabled={!instruction}
          onClick={() => instruction && replaceWithNothing(act, instruction)}
        />
        <Action icon="copy" name="Copy address" detail={where} onClick={() => copy(where)} />
        <Action
          icon="copy"
          name="Copy instruction"
          detail={text}
          disabled={!text}
          onClick={() => text && copy(text)}
        />
        <Action
          icon="copy"
          name="Copy all"
          detail="Registers and stack as text"
          disabled={!view}
          onClick={() => view && copy(asText(hit, view))}
        />
      </div>
      {view && view.operands.length > 0 && (
        <>
          <div className="pane-head">
            <h2>Worked with</h2>
          </div>
          <div className="choices">
            {view.operands.map((operand) => (
              <Action
                key={`${operand.address}/${operand.read}/${operand.written}`}
                icon="add"
                name={`Add to table: ${operand.location ?? operand.address}`}
                detail={`${[operand.read && "read", operand.written && "written"]
                  .filter(Boolean)
                  .join(" and ")}, ${operand.size} bytes${
                  operand.value === null ? "" : `, now ${operand.value}`
                }`}
                onClick={() => act(addToTable(operand))}
              />
            ))}
          </div>
        </>
      )}
    </>
  );
}
