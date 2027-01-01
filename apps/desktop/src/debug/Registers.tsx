import { memo, useState } from "react";
import { Headings, useColumns } from "../Headings";
import type { RegisterRow, RegistersView } from "../protocol";
import { Hint, Value } from "./Hint";
import { Section } from "./Section";

/** Changes a register. None where they can only be looked at. */
type Set = ((name: string, value: string) => void) | undefined;

/** The registers of a thread, in parts that open and close. */
export const Registers = memo(function Registers(props: {
  view: RegistersView;
  set?: Set;
  /** Whether a register holds something else than the time before. */
  changed?: (row: RegisterRow) => boolean;
  onShowCode: (address: string) => void;
}) {
  const { view, set, changed, onShowCode } = props;
  const columns = useColumns("reg-table", [60, 128]);
  const row = (r: RegisterRow) => (
    <Register key={r.name} row={r} set={set} changed={changed?.(r)} onShowCode={onShowCode} />
  );
  const on = view.bits.filter((b) => b.set).map((b) => b.name.toUpperCase());
  const floats = [...view.x87, ...view.vector];
  const filled = floats.filter((r) => /[1-9A-F]/.test(r.hex)).length;
  const rip = view.general.find((r) => r.name === "rip");
  return (
    <section className="column registers" aria-label="Registers" style={columns.style}>
      <div className="column-head reg-row">
        <Headings names={["Register", "Value", "Hint"]} of={columns} cell="span" />
      </div>
      <div className="fill">
        <Section name="General" open>
          {view.general.filter((r) => r !== rip).map(row)}
        </Section>
        <Section name="Flags" summary={on.join(" ")}>
          {row(view.flags)}
          <div className="flags">
            {view.bits.map((bit) => (
              <label key={bit.name} className="switch">
                <input
                  type="checkbox"
                  checked={bit.set}
                  disabled={!set || !bit.editable}
                  onChange={() => set?.(bit.name, bit.set ? "0" : "1")}
                />
                {bit.name.toUpperCase()}
              </label>
            ))}
          </div>
        </Section>
        {floats.length > 0 && (
          <Section name="Floats" summary={`${filled} filled`}>
            {view.control.map(row)}
            {floats.map(row)}
          </Section>
        )}
        <Section name="Special" summary={rip?.hint?.text ?? rip?.hex}>
          {rip && row(rip)}
        </Section>
      </div>
    </section>
  );
});

/** One register. A click on the value lets the user type another, where that can be done. */
function Register(props: {
  row: RegisterRow;
  set: Set;
  changed?: boolean;
  onShowCode: (address: string) => void;
}) {
  const { row, set, changed, onShowCode } = props;
  const [typed, setTyped] = useState<string | null>(null);
  const numbers = [...row.singles, ...row.doubles].join("  ");
  const done = () => {
    if (typed !== null && typed.trim() !== "" && typed.trim() !== row.hex) set?.(row.name, typed);
    setTyped(null);
  };
  return (
    <div className="reg-row">
      <span className="name">{row.name.toUpperCase()}</span>
      {typed !== null ? (
        <input
          className="mono"
          aria-label={`New value of ${row.name}`}
          // biome-ignore lint/a11y/noAutofocus: the user just chose to type here
          autoFocus
          spellCheck={false}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          onBlur={done}
          onKeyDown={(e) => {
            if (e.key === "Enter") done();
            if (e.key === "Escape") setTyped(null);
          }}
        />
      ) : set ? (
        <button
          type="button"
          className={changed ? "value mono changed" : "value mono"}
          title="Change"
          onClick={() => setTyped(row.name.startsWith("st") ? (row.doubles[0] ?? "") : row.hex)}
        >
          <Value hex={row.hex} />
        </button>
      ) : (
        <span className="value mono">
          <Value hex={row.hex} />
        </span>
      )}
      {numbers ? (
        <span className="dim">{numbers}</span>
      ) : (
        <Hint hint={row.hint} onShowCode={onShowCode} />
      )}
    </div>
  );
}
