import {
  type FormEvent,
  type KeyboardEvent,
  type MouseEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useCommands } from "../commands";
import { Drawn } from "../Drawn";
import { type Act, ask, type Seen } from "../engine";
import { Headings, useColumns } from "../Headings";
import { openContextMenu } from "../openContextMenu";
import type { Rows } from "../protocol";
import { RESULT_MENU } from "./resultMenu";

/** Height of a row in pixels. The style sheet gets it from here. */
const ROW = 26;
/** Browsers cannot scroll through more than this. */
const MOST_ROWS = 1_000_000;
/** Rows ready above and below those in sight. */
const SPARE = 10;
/** The engine gives no more rows at once. */
const MOST_AT_ONCE = 1000;
/** Ctrl+A selects this many at most: each is an address that is kept and sent back. */
const MOST_SELECTED = 10_000;

interface Props {
  status: Seen;
  want: (rows: Rows | null) => void;
  act: Act;
  onShowMemory: (address: string) => void;
}

export function Results(props: Props) {
  const { status } = props;
  const count = status.scan?.count ?? 0;
  const listed = Math.min(count, MOST_ROWS);
  return (
    <div className="results">
      {status.scan ? (
        // Another scan is another list: scrolling and selection start over.
        <List key={status.scan.id} {...props} listed={listed} />
      ) : (
        <>
          <div className="bar">
            <h2>Results</h2>
          </div>
          <p className="empty">
            {status.process
              ? "Scan for a value to find where it is kept."
              : "Select a process first."}
          </p>
        </>
      )}
    </div>
  );
}

/** Only the rows in sight are asked for and drawn. */
function List({ status, want, act, onShowMemory, listed }: Props & { listed: number }) {
  const columns = useColumns("results", [130, 90, 90]);
  const found = status.scan?.count ?? 0;
  const scroll = useRef<HTMLDivElement>(null);
  const [sight, setSight] = useState({ top: 0, height: 0 });
  /** By address, as most rows are not on the page. */
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  /** Numbers of the results where a range with Shift starts, and of the one chosen last. */
  const anchor = useRef(0);
  const current = useRef(-1);
  const choices = useRef(0);
  /** Whether the value to write to the selected results is asked for, and what is typed. */
  const [setting, setSetting] = useState(false);
  const [value, setValue] = useState("");
  /** What the last action left to say. */
  const [note, setNote] = useState("");

  const from = Math.max(0, Math.floor(sight.top / ROW) - SPARE);
  const count = Math.min(Math.ceil(sight.height / ROW) + 2 * SPARE, listed - from);

  const look = () => {
    const element = scroll.current;
    if (element) setSight({ top: element.scrollTop, height: element.clientHeight });
  };
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      const element = entry?.target;
      if (element) setSight({ top: element.scrollTop, height: element.clientHeight });
    });
    if (scroll.current) observer.observe(scroll.current);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (count > 0) want({ from, count });
    return () => want(null);
  }, [from, count, want]);

  const select = async (index: number, how: { shiftKey: boolean; ctrlKey: boolean }) => {
    const number = ++choices.current;
    current.current = index;
    if (!how.shiftKey) anchor.current = index;
    const from = Math.min(anchor.current, index);
    const count = Math.min(Math.abs(anchor.current - index) + 1, MOST_AT_ONCE);
    const doing = ask({ type: "results", from, count });
    // With a key held down, the next choice is made before this one is known.
    if (!(await act(doing)) || number !== choices.current) return;
    const addresses = (await doing).map((row) => row.address);
    setSelected((before) => {
      if (how.shiftKey || !how.ctrlKey) return new Set(addresses);
      const next = new Set(before);
      for (const address of addresses) if (!next.delete(address)) next.add(address);
      return next;
    });
  };
  const add = (addresses: string[]) => act(ask({ type: "addResults", addresses }));
  const only = selected.size === 1 ? [...selected][0] : undefined;

  const selectAll = async () => {
    const total = Math.min(listed, MOST_SELECTED);
    const number = ++choices.current;
    const addresses: string[] = [];
    for (let from = 0; from < total; from += MOST_AT_ONCE) {
      const doing = ask({ type: "results", from, count: Math.min(MOST_AT_ONCE, total - from) });
      if (!(await act(doing)) || number !== choices.current) return;
      addresses.push(...(await doing).map((row) => row.address));
    }
    anchor.current = 0;
    current.current = total - 1;
    setSelected(new Set(addresses));
    setNote(found > total ? `Only the first ${total.toLocaleString()} are selected` : "");
  };
  const remove = () => {
    if (selected.size > 0) act(ask({ type: "removeResults", addresses: [...selected] }));
  };
  /** One for each line. Values are known only for the rows in view, so it says if some are not. */
  const copy = (what: "address" | "value") => {
    const rows = status.rows.filter((row) => selected.has(row.address));
    const text = what === "address" ? [...selected] : rows.map((row) => row.value ?? "");
    const left = what === "value" ? selected.size - rows.length : 0;
    setNote(
      left > 0 ? `${left.toLocaleString()} values were not copied: they are out of view` : "",
    );
    act(navigator.clipboard.writeText(text.join("\n")));
  };
  const write = async (event: FormEvent) => {
    event.preventDefault();
    const doing = ask({ type: "writeResults", addresses: [...selected], value });
    if (!(await act(doing))) return;
    const failed = await doing;
    setNote(failed > 0 ? `${failed.toLocaleString()} could not be written` : "");
    if (failed === 0) setSetting(false);
  };

  /** A right click on a row that is not selected selects it alone. */
  const onContextMenu = (event: MouseEvent) => {
    const byKey = event.button !== 2;
    const row = byKey
      ? scroll.current?.querySelector(".row.selected")
      : (event.target as HTMLElement).closest(".row");
    const address = row?.getAttribute("data-result");
    if (!byKey && address && !selected.has(address)) {
      // A choice still on its way must not replace this one.
      choices.current++;
      anchor.current = current.current = Number(row?.getAttribute("data-index"));
      setSelected(new Set([address]));
    }
    openContextMenu(event, row ? RESULT_MENU : ["Select all results"], row);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey && event.key.toLowerCase() === "a") {
      event.preventDefault();
      selectAll();
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === "c" && selected.size > 0) {
      event.preventDefault();
      copy("address");
      return;
    }
    if (event.key === "Delete") remove();
    if (event.key === "Enter" && selected.size > 0) add([...selected]);
    const page = Math.max(1, Math.floor(sight.height / ROW) - 1);
    const last = listed - 1;
    const now = current.current;
    const to = {
      ArrowDown: now + 1,
      ArrowUp: now - 1,
      PageDown: now + page,
      PageUp: now - page,
      Home: 0,
      End: last,
    }[event.key];
    const element = scroll.current;
    if (to === undefined || last < 0 || !element) return;
    event.preventDefault();
    const index = Math.max(0, Math.min(to, last));
    const top = index * ROW;
    if (top < element.scrollTop) element.scrollTop = top;
    const lowest = top + ROW - element.clientHeight;
    if (lowest > element.scrollTop) element.scrollTop = lowest;
    select(index, event);
  };

  useCommands(
    "results",
    [
      { name: "Go to results", keys: "Ctrl+Shift+R", run: () => scroll.current?.focus() },
      {
        name: "Add selected results to table",
        listKeys: "Enter",
        disabled: selected.size === 0,
        run: () => add([...selected]),
      },
      {
        name: "Set value of selected results",
        disabled: selected.size === 0,
        run: () => setSetting(true),
      },
      {
        name: "Remove selected results",
        listKeys: "Delete",
        disabled: selected.size === 0,
        run: remove,
      },
      { name: "Select all results", listKeys: "Ctrl+A", run: selectAll },
      {
        name: "Copy result address",
        listKeys: "Ctrl+C",
        disabled: selected.size === 0,
        run: () => copy("address"),
      },
      {
        name: "Copy result value",
        disabled: selected.size === 0,
        run: () => copy("value"),
      },
      {
        name: "Show result in memory",
        disabled: !only,
        run: () => only && onShowMemory(only),
      },
    ],
    "table",
  );
  return (
    <>
      <div className="bar">
        <h2>Results</h2>
        <span className="gap" />
        <small className="dim">
          {found.toLocaleString()} found
          {found > listed && `, first ${listed.toLocaleString()} listed`}
        </small>
        {/* <button
          type="button"
          title="Write one value to the selected results"
          disabled={selected.size === 0}
          onClick={() => setSetting(!setting)}
        >
          Set value…
        </button>
        <button
          type="button"
          title="Delete. Undo brings them back"
          disabled={selected.size === 0}
          onClick={remove}
        >
          Remove
        </button>
        <button type="button" disabled={!only} onClick={() => only && onShowMemory(only)}>
          Show in memory
        </button>
        <button
          type="button"
          title="Enter, or double-click a result"
          disabled={selected.size === 0}
          onClick={() => add([...selected])}
        >
          Add to table{selected.size > 1 && ` (${selected.size})`}
        </button> */}
      </div>
      {(setting || note) && (
        <form className="set-value" onSubmit={write}>
          {setting && (
            <>
              <input
                aria-label="Value to write"
                placeholder={`Value for ${selected.size.toLocaleString()} selected`}
                autoComplete="off"
                spellCheck={false}
                // biome-ignore lint/a11y/noAutofocus: it opens because the user asked for it
                autoFocus
                value={value}
                onChange={(e) => setValue(e.target.value)}
              />
              <button type="submit" className="primary" disabled={selected.size === 0 || !value}>
                Set
              </button>
              <button type="button" onClick={() => setSetting(false)}>
                Close
              </button>
            </>
          )}
          {note && <small>{note}</small>}
        </form>
      )}
      <div className="row head" style={columns.style}>
        <Headings names={["Address", "Value", "Previous", "First"]} of={columns} cell="span" />
      </div>
      <div
        className="scroll"
        ref={scroll}
        role="listbox"
        aria-label="Results"
        aria-multiselectable
        tabIndex={0}
        onScroll={look}
        onKeyDown={onKeyDown}
        onContextMenu={onContextMenu}
      >
        <div className="all" style={{ ...columns.style, height: listed * ROW }}>
          <Drawn>
            {status.rows.map((row, i) => (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the list sees to keys
              <div
                key={row.address}
                data-result={row.address}
                data-index={status.from + i}
                role="option"
                tabIndex={-1}
                aria-selected={selected.has(row.address)}
                className={selected.has(row.address) ? "row selected" : "row"}
                style={{ height: ROW, top: (status.from + i) * ROW }}
                onClick={(e) => select(status.from + i, e)}
                onDoubleClick={() => add([row.address])}
              >
                <span title={row.address}>{row.location ?? row.address}</span>
                <span className={row.value === row.previous ? "" : "changed"}>
                  {row.value ?? "??"}
                </span>
                <span className="dim">{row.previous}</span>
                <span className="dim">{row.first}</span>
              </div>
            ))}
          </Drawn>
        </div>
      </div>
    </>
  );
}
