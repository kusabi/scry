import { type CSSProperties, useRef } from "react";
import { Divider } from "./Divider";
import { useWidths } from "./widths";

const LEAST = 48;

/** The columns of a table. The last has no width: it gets the rest. */
export function useColumns(name: string, usual: number[]) {
  const all = useWidths(name, usual, LEAST);
  // In a narrow pane they shrink, rather than scroll sideways.
  const columns = all.widths.map((w) => `minmax(${LEAST / 2}px, ${w}px)`).join(" ");
  /** For what holds the rows: they take their columns from here. */
  const style = { "--columns": `${columns} minmax(${LEAST}px, 1fr)` } as CSSProperties;
  return { ...all, style };
}

/** The cells of a header row, with lines between them to drag. */
export function Headings(props: {
  names: string[];
  of: ReturnType<typeof useColumns>;
  cell: "th" | "span";
}) {
  const { widths, set, reset } = props.of;
  return props.names.map((name, i) => (
    <Heading
      key={name}
      name={name}
      cell={props.cell}
      width={widths[i]}
      onWidth={(width) => set(i, width)}
      onReset={() => reset(i)}
    />
  ));
}

function Heading(props: {
  name: string;
  cell: "th" | "span";
  width: number | undefined;
  onWidth: (width: number) => void;
  onReset: () => void;
}) {
  const { name, cell: Cell, width, onWidth } = props;
  const box = useRef<HTMLTableCellElement>(null);
  return (
    <Cell className="heading" ref={box}>
      {name}
      {width !== undefined && (
        <Divider
          label={`Width of ${name}`}
          width={width}
          onStep={(by) => onWidth(width + by)}
          onDrag={(x) => onWidth(x - (box.current?.getBoundingClientRect().left ?? 0))}
          onReset={props.onReset}
        />
      )}
    </Cell>
  );
}
