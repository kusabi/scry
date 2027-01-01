import { type FormEvent, useRef, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import { Segments } from "../Field";
import type { Choice, Compare, Scope, Status, Style, Test, ValueType } from "../protocol";
import {
  hasLength,
  isInteger,
  isNumber,
  KindSelect,
  PLAIN_STYLE,
  sizeOf,
  TESTS,
  type TestInfo,
} from "../values";
import { ModuleSelect } from "./ModuleSelect";

/** One of a few, all in sight. */
const CHOICES: [Choice, string][] = [
  ["either", "Any"],
  ["yes", "Yes"],
  ["no", "No"],
];

export function ScanForm({ status, act }: { status: Status; act: Act }) {
  const [chosenKind, setKind] = useState<ValueType>("int");
  const [chosenTest, setTest] = useState<TestInfo["kind"]>("exact");
  const [value, setValue] = useState("");
  const [upTo, setUpTo] = useState("");
  const [not, setNot] = useState(false);
  const [writable, setWritable] = useState<Choice>("yes");
  const [executable, setExecutable] = useState<Choice>("either");
  const [shared, setShared] = useState(false);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [align, setAlign] = useState("");
  const [hex, setHex] = useState(false);
  const [chosenStyle, setStyle] = useState<Style>({ ...PLAIN_STYLE });
  const [chosenCompare, setCompare] = useState<Compare>("previous");

  const form = useRef<HTMLFormElement>(null);

  const scanning = status.progress !== null;
  const next = status.scan !== null;
  // A next scan keeps the kind of the first.
  const kind = status.scan?.kind ?? chosenKind;
  const possible = TESTS.filter(
    (t) =>
      (t.when === "both" || t.when === (next ? "next" : "first")) && (!hasLength(kind) || t.text),
  );
  // A next scan keeps this too.
  const notation = status.scan?.notation ?? (hex && isInteger(kind) ? "hex" : "signed");
  // And this.
  const style = status.scan?.style ?? chosenStyle;
  const test = possible.find((t) => t.kind === chosenTest) ?? (possible[0] as TestInfo);

  // Only tests of a next scan compare. What was saved is gone with a new scan.
  const compares = next && test.when === "next";
  const compare = chosenCompare === "saved" && !status.scan?.saved ? "previous" : chosenCompare;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const second = test.optional ? upTo.trim() || null : upTo;
    const values = [undefined, value, [value, second]][test.values];
    const plain = { kind: test.kind, values } as Test;
    const request: Test = not && test.kind !== "unknown" ? { kind: "not", values: plain } : plain;
    const scope: Scope = {
      writable,
      executable,
      shared,
      from: from.trim() || null,
      to: to.trim() || null,
      align: align ? Number(align) : null,
    };
    act(ask({ type: "scan", kind, test: request, scope, notation, style, compare }));
  };

  const canScan = !scanning && status.process?.running === true;
  useCommands(
    "scan",
    [
      {
        name: next ? "Next scan" : "First scan",
        keys: "Ctrl+Enter",
        disabled: !canScan,
        run: () => form.current?.requestSubmit(),
      },
      { name: "Cancel scan", disabled: !scanning, run: () => act(ask({ type: "cancelScan" })) },
      {
        name: "Undo scan",
        disabled: scanning || !status.scan?.canUndo,
        run: () => act(ask({ type: "undoScan" })),
      },
      {
        name: "Save scan",
        disabled: scanning || !next,
        run: () => act(ask({ type: "saveScan" })),
      },
      {
        name: "New scan",
        keys: "Ctrl+Shift+N",
        disabled: !next,
        run: () => act(ask({ type: "newScan" })),
      },
      {
        name: "Go to scan value",
        keys: "Ctrl+F",
        run: () =>
          form.current
            ?.querySelector<HTMLElement>("input:not([type]):enabled, select:enabled")
            ?.focus(),
      },
    ],
    "table",
  );

  // Only the first scan says where to look.
  const fixed = next || scanning;
  const example = kind === "bytes" ? "48 8B ?? 10" : "Value";
  const placeholder = test.values === 0 ? "No value needed" : test.values === 2 ? "From" : example;

  return (
    <form className="scan-form" ref={form} onSubmit={submit}>
      <div className="bar">
        <h2>Search</h2>
      </div>
      <div className="fields">
        <div className="control">
          <button
            type="button"
            className="lead"
            title="Type and show values as hexadecimal"
            aria-pressed={notation === "hex"}
            disabled={fixed || !isInteger(kind)}
            onClick={() => setHex(notation !== "hex")}
          >
            Hex
          </button>
          <input
            aria-label="Value"
            placeholder={placeholder}
            autoComplete="off"
            spellCheck={false}
            value={test.values === 0 ? "" : value}
            disabled={test.values === 0}
            onChange={(e) => setValue(e.target.value)}
          />
          {test.values === 2 && (
            <input
              aria-label="Up to"
              placeholder={test.optional ? "Up to (optional)" : "Up to"}
              autoComplete="off"
              value={upTo}
              onChange={(e) => setUpTo(e.target.value)}
            />
          )}
        </div>
        <div className="control">
          <button
            type="button"
            className="lead"
            title="Keep what does not pass the test"
            aria-pressed={not && test.kind !== "unknown"}
            disabled={test.kind === "unknown" || scanning}
            onClick={() => setNot(!not)}
          >
            Not
          </button>
          <select
            className="grow"
            aria-label="Scan type"
            value={test.kind}
            onChange={(e) => setTest(e.target.value as TestInfo["kind"])}
          >
            {possible.map((t) => (
              <option key={t.kind} value={t.kind}>
                {t.label}
              </option>
            ))}
          </select>
        </div>
        <div className="control">
          <button
            type="button"
            className="lead"
            title="Keep these results and their values to compare with"
            disabled={!next || scanning}
            onClick={() => act(ask({ type: "saveScan" }))}
          >
            Save scan
          </button>
          <select
            className="grow"
            aria-label="Compare with"
            value={compare}
            disabled={!compares || scanning}
            onChange={(e) => setCompare(e.target.value as Compare)}
          >
            <option value="previous">With previous scan</option>
            <option value="first">With first scan</option>
            <option value="saved" disabled={!status.scan?.saved}>
              With saved scan
            </option>
          </select>
        </div>
        <KindSelect label="Value type" value={kind} onChange={setKind} disabled={fixed} />
        {isNumber(kind) && (
          <div className="control">
            <button
              type="button"
              className="grow"
              title="The most significant byte comes first, as emulated consoles keep numbers"
              aria-pressed={style.bigEndian}
              disabled={fixed}
              onClick={() => setStyle({ ...style, bigEndian: !style.bigEndian })}
            >
              Big endian
            </button>
          </div>
        )}
        {kind === "text" && (
          <div className="control">
            <button
              type="button"
              className="grow"
              title="Two bytes for each character, as Windows programs keep text"
              aria-pressed={style.utf16}
              disabled={fixed}
              onClick={() => setStyle({ ...style, utf16: !style.utf16 })}
            >
              UTF-16
            </button>
            <button
              type="button"
              className="grow"
              title="Upper and lower case letters are not told apart"
              aria-pressed={!style.ignoreCase}
              disabled={fixed}
              onClick={() => setStyle({ ...style, ignoreCase: !style.ignoreCase })}
            >
              Match case
            </button>
          </div>
        )}
        <details className="advanced">
          <summary>Advanced options</summary>
          <fieldset disabled={fixed}>
            <span>Module</span>
            <ModuleSelect
              pid={status.process?.pid}
              act={act}
              from={from}
              to={to}
              onChoose={(from, to) => {
                setFrom(from);
                setTo(to);
              }}
            />
            <span>From</span>
            <input
              aria-label="From address"
              placeholder="Address"
              autoComplete="off"
              spellCheck={false}
              value={from}
              onChange={(e) => setFrom(e.target.value)}
            />
            <span>To</span>
            <input
              aria-label="To address"
              placeholder="Address"
              autoComplete="off"
              spellCheck={false}
              value={to}
              onChange={(e) => setTo(e.target.value)}
            />
            {/* Bytes are searched everywhere: code is not writable. */}
            {kind !== "bytes" && (
              <>
                <span>Writable</span>
                <Segments
                  label="Writable"
                  options={CHOICES}
                  value={writable}
                  onChange={setWritable}
                />
              </>
            )}
            <span>Executable</span>
            <Segments
              label="Executable"
              options={CHOICES}
              value={executable}
              onChange={setExecutable}
            />
            <span>Alignment</span>
            {/* Not chosen is the size of the value. Choosing the chosen one goes back to that. */}
            <Segments
              label="Alignment"
              options={[1, 2, 4, 8].map((n) => [n, String(n)])}
              value={align ? Number(align) : sizeOf(kind)}
              onChange={(n) => setAlign(align === String(n) ? "" : String(n))}
            />
            <span>Include</span>
            <button
              type="button"
              title="Emulators often keep the game's memory there"
              aria-pressed={shared}
              onClick={() => setShared(!shared)}
            >
              Shared memory
            </button>
          </fieldset>
        </details>
      </div>
      {/* Held at the bottom: what runs the scan is apart from what it looks for. */}
      <div className="actions">
        {scanning ? (
          <div className="control">
            <progress max={1} value={status.progress ?? 0} />
            <button type="button" onClick={() => act(ask({ type: "cancelScan" }))}>
              Cancel
            </button>
          </div>
        ) : (
          <div className="control">
            <button type="submit" className="primary grow" disabled={!canScan}>
              {next ? "Next scan" : "First scan"}
            </button>
            <button
              type="button"
              disabled={!status.scan?.canUndo}
              onClick={() => act(ask({ type: "undoScan" }))}
            >
              Undo
            </button>
            <button
              type="button"
              className="danger"
              title="Drops the results and starts over"
              disabled={!next}
              onClick={() => act(ask({ type: "newScan" }))}
            >
              New
            </button>
          </div>
        )}
      </div>
    </form>
  );
}
