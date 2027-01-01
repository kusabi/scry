import { useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, chooseFile, useAnswer } from "../engine";
import { Field, Head, Segments, Switch } from "../Field";
import { goTo, useGoals } from "../go";
import { Headings, useColumns } from "../Headings";
import { List, type Sight } from "../List";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { PointerAim, PointerSort, PointerStarts, PointerWish, ValueType } from "../protocol";
import { KindSelect } from "../values";

type Starts = PointerStarts["in"];
const STARTS: [Starts, string, string][] = [
  ["notWindows", "Not Windows", "In the program's own modules"],
  ["any", "Any", "In any module"],
  ["only", "Only…", "In the modules you name"],
];
const EVERYTHING: PointerWish = {
  module: null,
  length: null,
  offsets: [],
  value: null,
  sort: null,
  descending: false,
};
const words = (text: string) => text.split(/[\s,]+/).filter(Boolean);

/** Ways to a value that still lead there after the program has started again. */
export function PointersPage({ attached, act }: { attached: boolean; act: Act }) {
  const [target, setTarget] = useState<{ name: string; entry: number | null; address: string }>({
    name: "",
    entry: null,
    address: "",
  });
  const [kind, setKind] = useState<ValueType>("int");
  const [depth, setDepth] = useState("5");
  const [reach, setReach] = useState("800");
  const [starts, setStarts] = useState<Starts>("notWindows");
  const [names, setNames] = useState("");
  const [ends, setEnds] = useState("");
  useGoals((goal) => {
    if (goal.page !== "pointers") return;
    setTarget(goal);
    setKind(goal.kind);
  });

  const [sight, setSight] = useState<Sight>({ from: 0, count: 0 });
  const { data: view } = useAnswer("pointers", { type: "pointers", ...sight }, 200);
  const [wish, setWish] = useState(EVERYTHING);
  const [aim, setAim] = useState<"address" | "value">("value");
  const [aimed, setAimed] = useState("");
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const [anchor, setAnchor] = useState(0);
  const columns = useColumns("ways", [190, 240, 130]);

  const busy = view?.progress != null;
  const has = (view?.total ?? 0) > 0;
  const find = () =>
    act(
      ask({
        type: "pointer",
        do: "find",
        entry: target.entry,
        address: target.entry === null ? target.address : null,
        kind,
        settings: {
          depth: Number(depth) || 0,
          reach,
          starts: starts === "only" ? { in: "only", names: words(names) } : { in: starts },
          ends: words(ends),
        },
      }),
    );
  const list = (next: PointerWish) => {
    setWish(next);
    setPicked(new Set());
    act(ask({ type: "pointer", do: "list", wish: next }));
  };
  const sortBy = (sort: PointerSort) => {
    const same = JSON.stringify(sort) === JSON.stringify(wish.sort);
    list({ ...wish, sort, descending: same && !wish.descending });
  };
  const compare = (aim: PointerAim) => {
    setPicked(new Set());
    act(ask({ type: "pointer", do: "compare", aim }));
  };
  const add = (rows: number[]) => act(ask({ type: "pointer", do: "add", rows }));
  const files = async (save: boolean) => {
    const path = await chooseFile(save, "pointers");
    if (path) await ask({ type: "pointer", do: save ? "save" : "open", path });
  };
  const one = picked.size === 1 ? [...picked][0] : undefined;
  const at = (row: number) => view?.rows[row - sight.from];
  const row = one === undefined ? undefined : at(one);
  const copy = () =>
    row && act(navigator.clipboard.writeText(`${row.base} ${row.offsets.join(" ")}`));

  useCommands(
    "pointers",
    [
      {
        name: "Find pointers",
        disabled: !attached || busy || !(target.entry !== null || target.address),
        run: find,
      },
      {
        name: "Add pointers to table",
        listKeys: "Enter",
        disabled: !picked.size,
        run: () => add([...picked]),
      },
      {
        name: "Keep pointers that lead to the same place",
        disabled: one === undefined || busy,
        run: () => one !== undefined && compare({ to: "row", row: one }),
      },
      {
        name: "Undo pointer comparison",
        disabled: !view?.canUndo,
        run: () => act(ask({ type: "pointer", do: "undo" })),
      },
      { name: "Save pointers as…", disabled: !has, run: () => act(files(true)) },
      { name: "Open pointers…", run: () => act(files(false)) },
      {
        name: "Forget pointers",
        disabled: !has,
        run: () => act(ask({ type: "pointer", do: "forget" })),
      },
      { name: "Copy pointer", disabled: !row, run: copy },
      {
        name: "Show end of pointer in memory",
        disabled: !row?.address,
        run: () => row?.address && goTo({ page: "memory", address: row.address }),
      },
    ],
    "pointers",
  );
  const filter = (change: Partial<PointerWish>) => list({ ...wish, ...change });

  return (
    <Panes
      name="pointers"
      page="pointers"
      labels={["search", "comparison"]}
      left={
        <>
          <Head title="Find pointers to" />
          <div className="fields">
            {target.entry !== null ? (
              <div className="control">
                <span className="grow chosen">{target.name || "An entry of the table"}</span>
                <button
                  type="button"
                  title="Type an address instead"
                  onClick={() => setTarget({ name: "", entry: null, address: target.address })}
                >
                  Address…
                </button>
              </div>
            ) : (
              <>
                <Field
                  label="Address"
                  mono
                  value={target.address}
                  hint="Or right-click an entry of the table"
                  onChange={(address) => setTarget({ name: "", entry: null, address })}
                  onEnter={find}
                />
                <label>
                  Value type
                  <KindSelect value={kind} onChange={setKind} />
                </label>
              </>
            )}
            <div className="control">
              <Field
                label="Most offsets"
                title="How many pointers may follow each other, 1 to 10"
                value={depth}
                onChange={setDepth}
                onEnter={find}
              />
              <Field
                label="Largest offset"
                title="In hexadecimal"
                mono
                value={reach}
                onChange={setReach}
                onEnter={find}
              />
            </div>
            <div className="labelled">
              <span>Start in</span>
              <Segments label="Start in" options={STARTS} value={starts} onChange={setStarts} />
            </div>
            {starts === "only" && (
              <Field
                label="Modules"
                hint="game.exe, engine.dll"
                value={names}
                onChange={setNames}
              />
            )}
            <Field
              label="Last offsets, if known"
              hint="10 8"
              title="In hexadecimal. The last one is next to the value"
              mono
              value={ends}
              onChange={setEnds}
              onEnter={find}
            />
          </div>
          <div className="actions control">
            {busy ? (
              <>
                <progress max={1} value={view?.progress ?? 0} />
                <button type="button" onClick={() => act(ask({ type: "pointer", do: "cancel" }))}>
                  Cancel
                </button>
              </>
            ) : (
              <button
                type="button"
                className="primary grow"
                disabled={!attached || !(target.entry !== null || target.address)}
                onClick={find}
              >
                Find
              </button>
            )}
          </div>
        </>
      }
      middle={
        <>
          <Head title={view?.name ? `Pointers to ${view.name}` : "Pointers"}>
            {has && (
              <small>
                {view?.count.toLocaleString()}
                {view?.count !== view?.total && ` of ${view?.total.toLocaleString()}`}
                {view?.before != null && `, ${view.before.toLocaleString()} before`}
              </small>
            )}
          </Head>
          {view?.cut && <p className="notice">{view.cut}</p>}
          <div className="row head" style={columns.style}>
            <Headings names={["Start", "Offsets", "Leads to", "Value"]} of={columns} cell="span" />
          </div>
          <List
            label="Pointers"
            count={view?.count ?? 0}
            at={at}
            keyOf={(_, row) => row}
            isPicked={(_, row) => picked.has(row)}
            onPick={(_, row, how) => {
              if (how.shiftKey) {
                const [a, b] = [Math.min(anchor, row), Math.max(anchor, row)];
                setPicked(new Set(Array.from({ length: b - a + 1 }, (_, i) => a + i)));
                return;
              }
              setAnchor(row);
              const next = new Set(how.ctrlKey ? picked : []);
              if (!next.delete(row)) next.add(row);
              setPicked(next);
            }}
            onOpen={(_, row) => add([row])}
            onSight={setSight}
            onMenu={(event, item, row) =>
              openContextMenu(
                event,
                item
                  ? [
                      ["Add to table", "Add pointers to table"],
                      [
                        "Keep those that lead to the same place",
                        "Keep pointers that lead to the same place",
                      ],
                      ["Show in memory", "Show end of pointer in memory"],
                      ["Copy", "Copy pointer"],
                      null,
                      {
                        title: "Sort by",
                        items: [
                          "Sort pointers by start",
                          "Sort pointers by address",
                          "Sort pointers by value",
                        ],
                      },
                      null,
                      ["Undo comparison", "Undo pointer comparison"],
                      ["Save as…", "Save pointers as…"],
                      ["Forget all", "Forget pointers"],
                    ]
                  : [["Open…", "Open pointers…"]],
                row,
              )
            }
            style={columns.style}
            empty={
              busy
                ? "Searching…"
                : attached
                  ? "Addresses change each time a program starts. Pointers lead to the value in every run: find them here, start the program again, then keep those that still lead there."
                  : "Select a process first."
            }
          >
            {(way) => (
              <>
                <span className="mono" title={way.base}>
                  {way.base}
                </span>
                <span className="mono">{way.offsets.join("  ")}</span>
                <span className="mono">{way.address ?? "nowhere now"}</span>
                <span>{way.value}</span>
              </>
            )}
          </List>
          <SortCommands sortBy={sortBy} can={has} />
        </>
      }
      right={
        <>
          <Head title="Keep those that lead to" />
          <div className="fields">
            <Segments
              label="Compare by"
              value={aim}
              onChange={setAim}
              options={[
                ["value", "A value", "What the value is now"],
                ["address", "An address", "Where the value is now"],
              ]}
            />
            <div className="control">
              <input
                className={aim === "address" ? "mono" : undefined}
                aria-label={aim === "value" ? "Value now" : "Address now"}
                placeholder={aim === "value" ? "Value now" : "Address now"}
                spellCheck={false}
                value={aimed}
                onChange={(e) => setAimed(e.target.value)}
              />
              <button
                type="button"
                disabled={!has || busy || !aimed.trim()}
                onClick={() =>
                  compare(
                    aim === "value"
                      ? { to: "value", value: aimed }
                      : { to: "address", address: aimed },
                  )
                }
              >
                Compare
              </button>
            </div>
            <button
              type="button"
              disabled={!view?.canUndo}
              onClick={() => act(ask({ type: "pointer", do: "undo" }))}
            >
              Undo comparison
            </button>
            <h3>Show only</h3>
            <label>
              Starting in
              <select
                value={wish.module ?? ""}
                onChange={(e) => filter({ module: e.target.value || null })}
              >
                <option value="">Any module</option>
                {view?.modules.map((name) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
            </label>
            <label>
              Offsets
              <select
                value={wish.length ?? ""}
                onChange={(e) => filter({ length: e.target.value ? Number(e.target.value) : null })}
              >
                <option value="">Any number of them</option>
                {Array.from({ length: view?.depth ?? 0 }, (_, i) => (
                  <option key={i} value={i + 1}>
                    {i + 1}
                  </option>
                ))}
              </select>
            </label>
            <Wish
              key={`offsets ${wish.offsets.join()}`}
              label="With these offsets"
              hint="10 8"
              start={wish.offsets.join(" ")}
              onSet={(text) => filter({ offsets: words(text) })}
            />
            <Wish
              key={`value ${wish.value}`}
              label="With this value now"
              start={wish.value ?? ""}
              onSet={(text) => filter({ value: text || null })}
            />
            <Switch
              label="Largest first"
              on={wish.descending}
              disabled={!wish.sort}
              onChange={(descending) => filter({ descending })}
            />
          </div>
          <div className="actions control">
            <button
              type="button"
              className="primary grow"
              disabled={picked.size === 0}
              onClick={() => add([...picked])}
            >
              Add to table{picked.size > 1 && ` (${picked.size})`}
            </button>
          </div>
        </>
      }
    />
  );
}

/** Typed to the end before it is looked for. */
function Wish(props: { label: string; start: string; hint?: string; onSet: (to: string) => void }) {
  const [text, setText] = useState(props.start);
  const set = () => text.trim() !== props.start && props.onSet(text.trim());
  return (
    <Field label={props.label} hint={props.hint} value={text} onChange={setText} onEnter={set} />
  );
}

function SortCommands({ sortBy, can }: { sortBy: (by: PointerSort) => void; can: boolean }) {
  useCommands(
    "pointer-sort",
    [
      { name: "Sort pointers by start", disabled: !can, run: () => sortBy({ by: "base" }) },
      { name: "Sort pointers by address", disabled: !can, run: () => sortBy({ by: "address" }) },
      { name: "Sort pointers by value", disabled: !can, run: () => sortBy({ by: "value" }) },
    ],
    "pointers",
  );
  return null;
}
