import type { ReactNode } from "react";
import { Divider } from "../Divider";
import { useWidths } from "../widths";

const USUAL = [390, 350];
const LEAST = 160;

/** Code, registers and stack beside each other, with dividers to drag. */
export function HitColumns(props: {
  /** Kept widths go by this. */
  name: string;
  code: ReactNode;
  registers: ReactNode;
  stack: ReactNode;
}) {
  const { widths, set, reset } = useWidths(`${props.name}-columns`, USUAL, LEAST);
  const [code = LEAST, registers = LEAST] = widths;
  const divider = (column: number, label: string, width: number) => (
    <Divider
      label={label}
      width={width}
      onStep={(by) => set(column, width + by)}
      onDrag={(x) => {
        const parts = document.querySelectorAll<HTMLElement>(`[data-column="${props.name}"]`);
        const left = parts[column]?.getBoundingClientRect().left;
        if (left !== undefined) set(column, x - left);
      }}
      onReset={() => reset(column)}
    />
  );
  return (
    <div className="hit-columns">
      <div data-column={props.name} style={{ flex: `0 1 ${code}px` }}>
        {props.code}
      </div>
      {divider(0, "Width of code", code)}
      <div data-column={props.name} style={{ flex: `0 1 ${registers}px` }}>
        {props.registers}
      </div>
      {divider(1, "Width of registers", registers)}
      <div style={{ flex: "1 1 0", minWidth: 300 }}>{props.stack}</div>
    </div>
  );
}
