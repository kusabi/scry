/** Looks through the pointers of an object for a value, and narrows what it found. */

import { useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import { onEnter } from "../Field";
import { List } from "../List";
import { openContextMenu } from "../openContextMenu";
import type { ValueType } from "../protocol";
import type { ValuePath } from "../protocolTools";
import type { Target } from "./model";

/** Numbers only, with the name and size that a field of one has. */
const KINDS: [ValueType, string, number][] = [
  ["byte", "Byte", 1],
  ["short", "2 Bytes", 2],
  ["int", "4 Bytes", 4],
  ["long", "8 Bytes", 8],
  ["float", "Float", 4],
  ["double", "Double", 8],
];
const LEVELS = [1, 2, 3, 4, 5];
/** As many as the engine gives. */
const MOST = 500;

export function FindValueView(props: {
  way: string;
  attached: boolean;
  act: Act;
  onOpen: (target: Target) => void;
}) {
  const { way, attached, act } = props;
  const [text, setText] = useState("");
  const [kind, setKind] = useState<ValueType>("int");
  const [levels, setLevels] = useState(3);
  const [found, setFound] = useState<{ paths: ValuePath[]; kind: ValueType } | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const paths = found?.paths ?? [];
  const path = paths.find((p) => p.way === picked);
  const can = attached && way !== "" && text.trim() !== "" && !busy;

  const search = async (within: boolean) => {
    if (!can) return;
    setBusy(true);
    // The paths found before hold numbers of the type they were found with.
    const as = within && found ? found.kind : kind;
    const wish = { way, kind: as, value: text.trim(), levels };
    await act(
      ask({
        type: "findValue",
        ...wish,
        within: within ? paths.map((p) => p.offsets) : null,
      }).then((next) => {
        setFound({ paths: next ?? [], kind: as });
      }),
    );
    setBusy(false);
  };
  const add = () => {
    const kindOf = KINDS.find(([k]) => k === found?.kind);
    if (!path || !kindOf) return;
    const [, name, size] = kindOf;
    act(
      ask({
        type: "object",
        do: "addPlace",
        way: path.way,
        name: `Found ${path.text}`,
        kind: name,
        size,
      }),
    );
  };
  /** The object that the path ends in. */
  const holder = (p: ValuePath) => p.way.replace(/^\[(.*)\][^\]]*$/, "[$1]");

  useCommands(
    "find-value",
    [
      { name: "Find paths to value", disabled: !can, run: () => search(false) },
      {
        name: "Search again in paths found",
        disabled: !can || paths.length === 0,
        run: () => search(true),
      },
      { name: "Add path to table", listKeys: "Enter", disabled: !path, run: add },
      {
        name: "Open object at end of path",
        disabled: !path,
        run: () => path && props.onOpen({ way: holder(path), type: null }),
      },
      {
        name: "Copy path to value",
        disabled: !path,
        run: () => path && act(navigator.clipboard.writeText(path.way)),
      },
    ],
    "objects",
  );

  return (
    <>
      <div className="bar">
        <input
          className="mono"
          aria-label="Value to find"
          placeholder="Value to find"
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => onEnter(e, () => search(paths.length > 0))}
        />
        <select
          aria-label="Type of the value"
          value={kind as string}
          onChange={(e) => setKind(e.target.value as ValueType)}
        >
          {KINDS.map(([k, name]) => (
            <option key={name} value={k as string}>
              {name}
            </option>
          ))}
        </select>
        <select
          aria-label="Pointers away"
          title="How many pointers away the value may be"
          value={levels}
          onChange={(e) => setLevels(Number(e.target.value))}
        >
          {LEVELS.map((n) => (
            <option key={n} value={n}>
              {n === 1 ? "1 level" : `${n} levels`}
            </option>
          ))}
        </select>
        <button type="button" className="primary" disabled={!can} onClick={() => search(false)}>
          Find
        </button>
        <button
          type="button"
          title="Keeps the paths that lead to this value now"
          disabled={!can || paths.length === 0}
          onClick={() => search(true)}
        >
          Search these
        </button>
      </div>
      <div className="row head paths">
        <span>Path</span>
        <span>Value when searched</span>
      </div>
      <List
        label="Paths to the value"
        count={paths.length}
        at={(row) => paths[row]}
        keyOf={(p) => p.way}
        isPicked={(p) => p.way === picked}
        onPick={(p) => setPicked(p.way)}
        onOpen={add}
        onMenu={(event, p, element) =>
          p &&
          openContextMenu(
            event,
            [
              ["Add to table", "Add path to table"],
              ["Open the object it ends in", "Open object at end of path"],
              ["Copy", "Copy path to value"],
            ],
            element,
          )
        }
        style={{ "--columns": "minmax(0, 2fr) minmax(0, 1fr)" } as React.CSSProperties}
        empty={
          busy
            ? "Searching…"
            : !way || !attached
              ? "Open an object of a running program first."
              : found
                ? "No path leads to this value. Try more levels or another type of number."
                : "Finds the paths from this object to a value, through its pointers. Change the value in the program, type the new one and choose Search these to narrow them down."
        }
      >
        {(p) => (
          <>
            <span className="mono" title={p.way}>
              {p.text}
            </span>
            <span className="mono">{p.value ?? "??"}</span>
          </>
        )}
      </List>
      {paths.length > 0 && (
        <div className="bar">
          <small>
            {paths.length.toLocaleString()} {paths.length === MOST ? "paths, the first" : "paths"}
          </small>
          <span className="gap" />
          <button type="button" disabled={!path} onClick={add}>
            Add to table
          </button>
        </div>
      )}
    </>
  );
}
