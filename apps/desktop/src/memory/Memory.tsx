import { type KeyboardEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import { openContextMenu } from "../openContextMenu";
import type { Status, ValueType } from "../protocol";
import { useHandlers } from "../useHandlers";
import {
  clamp,
  hex,
  hexByte,
  PER_ROW,
  parseAddress,
  SHOW_AS,
  type ShowAs,
  showValue,
  widthOf,
} from "./format";
import { MemoryHead } from "./MemoryHead";
import { MemoryRows, type Selection } from "./MemoryRows";
import { useBytes } from "./useBytes";

/** As high as a row in the style sheet. */
const ROW = 23;
/** Most bytes that can be selected at once, as the engine takes no more. */
const MOST = 4096n;
/** Where the code of a program nearly always starts, from the start of its file. */
const CODE_START = 0x1000n;
/** Most entries that one "Add to table" makes. */
const MOST_ADDED = 100;

/** Bytes and text from any address. Only the rows on screen are read. */
export function Memory(props: {
  target: { address: string } | null;
  status: Status;
  act: Act;
  shown: boolean;
}) {
  const { target, status, act, shown } = props;
  const [top, setTop] = useState<bigint | null>(null);
  const [rows, setRows] = useState(0);
  const [as, setAs] = useState<ShowAs>("bytes");
  const [typed, setTyped] = useState("");
  const [value, setValue] = useState("");
  const [message, setMessage] = useState("");
  /** Where the selection starts and where it was taken to. */
  const [ends, setEnds] = useState<{ anchor: bigint; last: bigint } | null>(null);
  const [inText, setInText] = useState(false);
  const [pending, setPending] = useState("");
  const view = useRef<HTMLDivElement>(null);
  const width = widthOf(as);
  const lastRow = (1n << 64n) - BigInt(Math.max(rows, 1) * PER_ROW);
  const { looked, problem, look } = useBytes(top ?? 0n, top === null ? 0 : rows * PER_ROW, shown);

  const selection = useMemo((): Selection | null => {
    if (!ends) return null;
    const [low, high] =
      ends.anchor < ends.last ? [ends.anchor, ends.last] : [ends.last, ends.anchor];
    return { start: low, end: high + BigInt(width - 1) };
  }, [ends, width]);
  const length = selection ? Number(selection.end - selection.start) + 1 : 0;

  const select = (address: bigint, extend: boolean) => {
    setPending("");
    setEnds((before) => {
      let anchor = extend && before ? before.anchor : address;
      if (address - anchor >= MOST) anchor = address - MOST + BigInt(width);
      if (anchor - address >= MOST) anchor = address + MOST - BigInt(width);
      return { anchor, last: address };
    });
  };

  const { onSelect } = useHandlers({
    onSelect: (from: bigint, _: number, extend: boolean, text: boolean) => {
      setInText(text);
      select(from - (from % BigInt(width)), extend);
      view.current?.focus();
    },
  });

  const go = (address: bigint) => {
    setTop(clamp(address - (address % BigInt(PER_ROW)), lastRow));
    setEnds({ anchor: address, last: address });
    setPending("");
    setMessage("");
  };
  useEffect(() => {
    const address = target && parseAddress(target.address);
    if (address != null) {
      go(address);
      view.current?.focus();
    }
  }, [target]);
  // Another process is other memory.
  useEffect(() => {
    setTop(null);
    setEnds(null);
    setMessage("");
  }, [status.process?.pid]);
  // With nowhere to go yet, the program itself is shown.
  useEffect(() => {
    if (status.process?.pid === undefined) return;
    let old = false;
    ask({ type: "modules" }).then(
      // The first module is the program.
      ([main]) => {
        if (old || !main) return;
        const start = BigInt(`0x${main.base}`) + CODE_START;
        setTop((top) => top ?? start);
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [status.process?.pid]);

  useLayoutEffect(() => {
    const element = view.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      if (element.clientHeight > 0) setRows(Math.floor(element.clientHeight / ROW));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const write = async (address: bigint, kind: ValueType | null, text: string, size?: number) => {
    const request = {
      type: "write",
      address: hex(address),
      kind,
      value: text,
      length: size ?? null,
    } as const;
    const done = await act(ask(request));
    look();
    return done;
  };
  const undo = async () => {
    await act(ask({ type: "undoWrite" }));
    look();
  };
  const set = () => {
    if (!selection) return;
    write(selection.start, as === "bytes" ? null : as, value, length);
  };

  /** The selected bytes. Null unless all of them can be read and are on screen. */
  const chosen = () => {
    if (!selection || !looked) return null;
    const from = Number(selection.start - looked.from);
    const to = from + length;
    if (from < 0 || to > looked.bytes.length) return null;
    if (!looked.readable.subarray(from, to).every((r) => r === 1)) return null;
    return looked.bytes.slice(from, to);
  };
  const copy = () => {
    const bytes = chosen();
    if (!bytes) {
      setMessage("Only what is on screen and can be read can be copied");
      return;
    }
    const values = [];
    for (let i = 0; i < bytes.length; i += width) {
      values.push(showValue(bytes.subarray(i, i + width), as));
    }
    navigator.clipboard.writeText(inText ? new TextDecoder().decode(bytes) : values.join(" "));
  };
  const add = () => {
    if (!selection) return;
    const start = selection.start;
    if (inText) {
      act(ask({ type: "addRange", address: hex(start), kind: "text", length }));
      return;
    }
    if (as !== "bytes") {
      const count = Math.min(length / width, MOST_ADDED);
      const each = (_: unknown, i: number) => hex(start + BigInt(i * width));
      const addresses = Array.from({ length: count }, each);
      act(ask({ type: "addAddresses", addresses, kind: as }));
      return;
    }
    // A number if it has the size of one, else a text.
    const sizes: Record<number, ValueType> = { 1: "byte", 2: "short", 4: "int", 8: "long" };
    const kind = sizes[length] ?? "text";
    act(ask({ type: "addRange", address: hex(start), kind, length }));
  };

  const typedAddress = async () => {
    try {
      const address = parseAddress(await ask({ type: "resolve", address: typed }));
      if (address === null) return;
      go(address);
      setTyped("");
      view.current?.focus();
    } catch (error) {
      setMessage(String(error));
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey) {
      const run = { c: copy, z: undo }[event.key.toLowerCase()];
      if (!run) return;
      event.preventDefault();
      run();
      return;
    }
    if (event.altKey || top === null) return;
    const row = BigInt(PER_ROW);
    const page = BigInt(Math.max(1, rows - 1)) * row;
    const step = {
      ArrowLeft: -BigInt(width),
      ArrowRight: BigInt(width),
      ArrowUp: -row,
      ArrowDown: row,
      PageUp: -page,
      PageDown: page,
    }[event.key];
    if (step !== undefined) {
      event.preventDefault();
      const to = clamp((ends?.last ?? top) + step);
      select(to, event.shiftKey);
      const shownRows = BigInt(Math.max(1, rows)) * row;
      if (to < top) setTop(clamp(to - (to % row), lastRow));
      else if (to >= top + shownRows) setTop(clamp(to - (to % row) - shownRows + row, lastRow));
      return;
    }
    if (event.key === "Escape") setPending("");
    if (!selection || event.key.length !== 1) return;
    const next = () => select(selection.start + BigInt(inText ? 1 : width), false);
    if (inText) {
      event.preventDefault();
      write(selection.start, "text", event.key).then((done) => done && next());
    } else if (/^[0-9a-f]$/i.test(event.key)) {
      event.preventDefault();
      if (as !== "bytes") {
        setMessage('Type values into the box and use "Set". Typing changes bytes.');
      } else if (!pending) {
        setEnds({ anchor: selection.start, last: selection.start });
        setPending(event.key.toUpperCase());
      } else {
        setPending("");
        write(selection.start, null, pending + event.key).then((done) => done && next());
      }
    }
  };

  useCommands(
    "memory",
    [
      { name: "Go to memory", run: () => view.current?.focus() },
      { name: "Copy bytes", listKeys: "Ctrl+C", disabled: !selection, run: copy },
      { name: "Add bytes to table", disabled: !selection, run: add },
      { name: "Undo write", listKeys: "Ctrl+Z", disabled: !status.undoable, run: undo },
    ],
    "code",
  );

  const first = selection && chosen()?.[0];
  return (
    <div className="memory">
      <div className="bar">
        <form
          onSubmit={(event) => {
            event.preventDefault();
            typedAddress();
          }}
        >
          <input
            className="mono"
            aria-label="Go to memory address"
            placeholder="Go to address"
            autoComplete="off"
            spellCheck={false}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
          />
        </form>
        <select
          aria-label="Show as"
          value={as}
          onChange={(e) => {
            setAs(e.target.value as ShowAs);
            setEnds(null);
            setPending("");
          }}
        >
          {SHOW_AS.map(([key, name]) => (
            <option key={key} value={key}>
              {name}
            </option>
          ))}
        </select>
        <small>
          {selection
            ? `${length} ${length === 1 ? "byte" : "bytes"} at ${hex(selection.start)}`
            : "Nothing selected"}
          {length === 1 && first != null && `: ${hexByte(first)} is ${first}`}
        </small>
        <span className="gap" />
        <form
          onSubmit={(event) => {
            event.preventDefault();
            set();
          }}
        >
          <input
            className="mono set"
            aria-label="New value"
            placeholder={as === "bytes" ? "Bytes, as 90 90" : "Value"}
            autoComplete="off"
            spellCheck={false}
            value={value}
            onChange={(e) => setValue(e.target.value)}
          />
          <button type="submit" disabled={!selection || !value}>
            Set
          </button>
        </form>
      </div>
      {(message || problem) && (
        <span className="message" role="alert">
          {message || problem}
        </span>
      )}
      {top !== null && <MemoryHead address={selection?.start ?? top} status={status} />}
      <div
        className="scroll memory-view"
        ref={view}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: same
        tabIndex={0}
        role="application"
        aria-label="Memory"
        onKeyDown={onKeyDown}
        onContextMenu={(event) => {
          // A byte that is not selected gets selected, as by a click.
          const byte = (event.target as HTMLElement).closest<HTMLElement>("[data-address]");
          if (byte && !byte.classList.contains("selected")) byte.click();
          openContextMenu(event, ["Copy bytes", "Add bytes to table", null, "Undo write"]);
        }}
        onWheel={(e) => {
          const by = BigInt(Math.sign(e.deltaY) * 3 * PER_ROW);
          setTop((top) => (top === null ? top : clamp(top + by, lastRow)));
        }}
      >
        {top === null ? (
          <p className="empty">
            Type an address above, or use "Show in memory" on a result, an address or a line of
            code.
          </p>
        ) : (
          <MemoryRows
            top={top}
            rows={rows}
            as={as}
            looked={looked}
            selection={selection}
            pending={pending}
            inText={inText}
            onSelect={onSelect}
          />
        )}
      </div>
    </div>
  );
}
