import { type ReactNode, useRef } from "react";
import { type Page, useCommands } from "../commands";
import { Divider } from "../Divider";
import { useWidths } from "../widths";

const LEFT = 0;
const RIGHT = 1;
const USUAL = [320, 300];
const LEAST = 240;
const DIVIDER = 1;

/** Two or three panes with dividers to drag. The middle one gets what the others leave. */
export function Panes(props: {
  left: ReactNode;
  middle: ReactNode;
  right?: ReactNode;
  /** Of a page other than the table: its widths are kept apart. */
  name?: string;
  page?: Page;
  /** What the outer panes hold, for who cannot see them. */
  labels?: [left: string, right: string];
}) {
  const page = props.page ?? "table";
  const box = useRef<HTMLElement>(null);
  const hasRight = props.right !== undefined;
  const { widths, set, reset, resetAll } = useWidths(props.name ?? "panes", USUAL, LEAST);
  const [left = LEAST, right = LEAST] = widths;
  useCommands(
    props.name ?? "panes",
    [
      {
        name: page === "table" ? "Reset pane widths" : `Reset pane widths of ${page}`,
        run: resetAll,
      },
    ],
    page,
  );

  const divider = (side: typeof LEFT | typeof RIGHT) => {
    const [width, other] = side === LEFT ? [left, hasRight ? right : 0] : [right, left];
    const change = (to: number) => {
      const all = box.current?.clientWidth ?? 0;
      set(side, Math.min(to, all - other - LEAST - 2 * DIVIDER));
    };
    return (
      <Divider
        label={`Width of ${(props.labels ?? ["results", "search"])[side]}`}
        width={width}
        // Away from its own pane makes that wider.
        onStep={(by) => change(side === LEFT ? width + by : width - by)}
        onDrag={(x) => {
          const edges = box.current?.getBoundingClientRect();
          if (edges) change((side === LEFT ? x - edges.left : edges.right - x) - DIVIDER / 2);
        }}
        onReset={() => reset(side)}
      />
    );
  };
  // In a small window the outer ones shrink.
  const outer = (width: number) => `minmax(${LEAST - 20}px, ${width}px)`;
  const last = hasRight ? ` ${DIVIDER}px ${outer(right)}` : "";
  const gridTemplateColumns = `${outer(left)} ${DIVIDER}px minmax(0, 1fr)${last}`;
  return (
    <main ref={box} style={{ gridTemplateColumns }}>
      <section>{props.left}</section>
      {divider(LEFT)}
      <section>{props.middle}</section>
      {hasRight && divider(RIGHT)}
      {hasRight && <section>{props.right}</section>}
    </main>
  );
}
