import {
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

/** Height of a row in pixels. */
const ROW = 26;
/** Rows ready above and below those in sight. */
const SPARE = 10;
/** Browsers cannot scroll through more than this. */
const MOST_ROWS = 1_000_000;

export interface Sight {
  from: number;
  count: number;
}

/**
 * A list of any length, of which only the rows in sight are drawn. `at` gives what is in a row, or
 * nothing if that is not here yet: `onSight` tells which rows are needed.
 */
export function List<T>(props: {
  label: string;
  count: number;
  at: (row: number) => T | undefined;
  keyOf: (item: T, row: number) => string | number;
  isPicked: (item: T, row: number) => boolean;
  onPick: (item: T, row: number, how: { shiftKey: boolean; ctrlKey: boolean }) => void;
  /** Enter or a double click. */
  onOpen?: (item: T, row: number) => void;
  /** Shift+F10, the menu key or a right click. What was clicked is picked before. */
  onMenu?: (event: MouseEvent, item: T | undefined, row: Element | null) => void;
  /** Other keys. True if it did something. */
  onKey?: (event: KeyboardEvent, row: number) => boolean;
  onSight?: (sight: Sight) => void;
  /** Widths of the columns, as `useColumns` gives them. */
  style?: CSSProperties;
  classOf?: (item: T) => string | undefined;
  empty?: ReactNode;
  /** A row to bring into sight, when this changes. */
  reveal?: number | null;
  children: (item: T, row: number) => ReactNode;
}) {
  const { at, onSight, reveal } = props;
  const count = Math.min(props.count, MOST_ROWS);
  const box = useRef<HTMLDivElement>(null);
  const [sight, setSight] = useState({ top: 0, height: 0 });
  /** Where the keyboard is. */
  const current = useRef(0);

  const from = Math.max(0, Math.min(Math.floor(sight.top / ROW) - SPARE, count));
  const shown = Math.max(0, Math.min(Math.ceil(sight.height / ROW) + 2 * SPARE, count - from));

  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const look = () => setSight({ top: element.scrollTop, height: element.clientHeight });
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => onSight?.({ from, count: shown }), [from, shown, onSight]);

  const showRow = (row: number) => {
    const element = box.current;
    if (!element) return;
    const top = row * ROW;
    if (top < element.scrollTop) element.scrollTop = top;
    const lowest = top + ROW - element.clientHeight;
    if (lowest > element.scrollTop) element.scrollTop = lowest;
  };
  useLayoutEffect(() => {
    if (reveal == null || reveal < 0) return;
    current.current = reveal;
    showRow(reveal);
  }, [reveal]);

  const pick = (row: number, how: { shiftKey: boolean; ctrlKey: boolean }) => {
    const item = at(row);
    if (item === undefined) return;
    current.current = row;
    props.onPick(item, row, how);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.target !== box.current) return;
    const now = current.current;
    if (props.onKey?.(event, now)) return event.preventDefault();
    const page = Math.max(1, Math.floor(sight.height / ROW) - 1);
    const to = {
      ArrowDown: now + 1,
      ArrowUp: now - 1,
      PageDown: now + page,
      PageUp: now - page,
      Home: 0,
      End: count - 1,
    }[event.key];
    const item = at(now);
    if (event.key === "Enter" && item !== undefined) {
      event.preventDefault();
      props.onOpen?.(item, now);
    }
    if (to === undefined || count === 0) return;
    event.preventDefault();
    const row = Math.max(0, Math.min(to, count - 1));
    showRow(row);
    pick(row, event);
  };
  const onContextMenu = (event: MouseEvent) => {
    if ((event.target as Element).closest("input, textarea")) return;
    const byKey = event.button !== 2;
    const row = byKey
      ? box.current?.querySelector(`[data-row="${current.current}"]`)
      : (event.target as Element).closest("[data-row]");
    const number = Number(row?.getAttribute("data-row") ?? -1);
    const item = row ? at(number) : undefined;
    if (item !== undefined && !props.isPicked(item, number)) {
      pick(number, { shiftKey: false, ctrlKey: false });
    }
    props.onMenu?.(event, item, row ?? null);
  };

  const rows: ReactNode[] = [];
  for (let row = from; row < from + shown; row++) {
    const item = at(row);
    if (item === undefined) continue;
    const picked = props.isPicked(item, row);
    rows.push(
      // biome-ignore lint/a11y/useKeyWithClickEvents: the list sees to keys
      <div
        key={props.keyOf(item, row)}
        data-row={row}
        role="option"
        tabIndex={-1}
        aria-selected={picked}
        className={["item", picked && "selected", props.classOf?.(item)].filter(Boolean).join(" ")}
        style={{ height: ROW, top: row * ROW }}
        onClick={(event) => {
          if (!(event.target as Element).closest("button, input, select")) pick(row, event);
        }}
        onDoubleClick={() => props.onOpen?.(item, row)}
      >
        {props.children(item, row)}
      </div>,
    );
  }
  return (
    <div
      className="scroll list"
      ref={box}
      role="listbox"
      aria-label={props.label}
      tabIndex={0}
      onScroll={(e) =>
        setSight({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })
      }
      onKeyDown={onKeyDown}
      onContextMenu={onContextMenu}
    >
      {count === 0 ? (
        <div className="empty">{props.empty}</div>
      ) : (
        <div className="all" style={{ ...props.style, height: count * ROW }}>
          {rows}
        </div>
      )}
    </div>
  );
}
