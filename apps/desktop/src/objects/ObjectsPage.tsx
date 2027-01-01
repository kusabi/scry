import { type KeyboardEvent, useContext, useEffect, useRef, useState } from "react";
import { useCommands } from "../commands";
import { PageShown } from "../Drawn";
import { type Act, ask, useAnswer } from "../engine";
import { onEnter, Problem } from "../Field";
import { goTo, useGoals } from "../go";
import type { Items } from "../Menu";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { Access } from "../protocol";
import type { GlobalEdit } from "../protocolTools";
import { type Hand, pointsTo } from "./Cells";
import { FieldsView } from "./FieldsView";
import { FindValueView } from "./FindValueView";
import { GraphView } from "./GraphView";
import { JsonView } from "./JsonView";
import { KnownList } from "./KnownList";
import { MemoryView } from "./MemoryView";
import {
  type Cell,
  editOf,
  fieldName,
  globalAt,
  hasLength,
  newGlobal,
  nextUnnamed,
  offsetText,
  type Place,
  parseOffset,
  placesOf,
  type Target,
  type TreeRow,
  treeOf,
  writeRequest,
} from "./model";
import { type Comparing, Places } from "./Places";

type View = "table" | "memory" | "fields" | "graph" | "json" | "find";
const VIEWS: [View, string, string][] = [
  ["table", "Table", "Each place, with a guess for what has no name yet"],
  ["memory", "Memory", "The bytes, and what they belong to"],
  ["fields", "Fields", "What the structure has, and what is inside that"],
  ["graph", "Graph", "The objects that it leads to"],
  ["json", "JSON", "Written out as text"],
  ["find", "Find value", "Paths from the object to a value"],
];
const NOWHERE: Target = { way: "", type: null };
const NEW_TYPE = "+";

const PLACE_MENU: Items = [
  ["Edit value", "Edit value of place"],
  ["Rename", "Edit name of place"],
  ["Change type", "Edit type of place"],
  ["Change offset", "Edit offset of place"],
  ["Change length", "Edit length of place"],
  null,
  ["Open what is there", "Open object of place"],
  ["Compare with what is there", "Compare with object of place"],
  null,
  ["Add to table", "Add place to table"],
  ["Show in memory", "Show place in memory"],
  {
    title: "Find what",
    items: [
      ["Writes", "Find what writes place"],
      ["Accesses", "Find what accesses place"],
    ],
  },
  {
    title: "Copy",
    items: [
      ["Address", "Copy address of place"],
      ["Value", "Copy value of place"],
      ["Way to it", "Copy way to place"],
    ],
  },
  null,
  "Add field",
  "Remove field",
];

/** The globals and structures that the table knows, and what is in the objects of the program. */
export function ObjectsPage({ attached, act }: { attached: boolean; act: Act }) {
  const shownPage = useContext(PageShown);
  const { data: known } = useAnswer("known", { type: "known" }, 500);
  /** Where the user has been, and which of them is shown. */
  const [history, setHistory] = useState<{ targets: Target[]; at: number }>({
    targets: [NOWHERE],
    at: 0,
  });
  const target = history.targets[history.at] ?? NOWHERE;
  const { way } = target;
  const typeRow = known?.types.find((t) => t.name === target.type);
  // One that was taken away is none.
  const type = typeRow?.name ?? null;
  const global = globalAt(way, known);

  const [wanted, setView] = useState<View>("table");
  const [comparing, setComparing] = useState<Comparing>({ on: false, others: [] });
  const [size, setSize] = useState("");
  const [levels, setLevels] = useState(2);
  /** What is unfolded in Fields and JSON, and what was turned on or off in Graph. */
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [turned, setTurned] = useState<Record<string, boolean>>({});
  const [picked, setPicked] = useState<string | null>(null);
  const [editing, setEditing] = useState<Hand["editing"]>(null);
  /** The name of what was just made: it is typed over on the left once the table has it. */
  const [made, setMade] = useState<string | null>(null);
  /** The offset of a field that was just added. */
  const [added, setAdded] = useState<number | null>(null);
  const [mistake, setMistake] = useState("");
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const viewBox = useRef<HTMLDivElement>(null);
  const addressBox = useRef<HTMLInputElement>(null);

  const live = attached && way !== "";
  const hasFields = (typeRow?.fields ?? 0) > 0;
  /** Why a view cannot be shown, or nothing if it can. */
  const whyNot = (view: View) => {
    if (view === "fields")
      return type ? "" : "Needs a structure: pick one, or name a place in Table";
    if (!attached) return "Needs a program: attach to it first";
    if (!way) return "Needs an address";
    if ((view === "graph" || view === "json") && !hasFields) {
      return "Needs a structure with fields: name a place in Table";
    }
    return "";
  };
  // What was chosen comes back once it is possible.
  const view = !whyNot(wanted) ? wanted : !live && type ? "fields" : "table";

  const leave = () => {
    setPicked(null);
    setEditing(null);
    setSize("");
    setMistake("");
  };
  const visit = (to: Target) => {
    leave();
    // Other objects stay only while they are of the same kind.
    if (to.type !== target.type) setComparing({ on: false, others: [] });
    if (to.way !== way || to.type !== target.type) setOpen(new Set());
    setHistory((was) => {
      const now = was.targets[was.at];
      if (JSON.stringify(now) === JSON.stringify(to)) return was;
      const targets = [...was.targets.slice(0, was.at + 1), to];
      return { targets, at: targets.length - 1 };
    });
  };
  /** The same place seen another way: not a step of its own. */
  const replace = (to: Target) =>
    setHistory((was) => ({ ...was, targets: was.targets.with(was.at, to) }));
  const step = (by: number) => {
    leave();
    setComparing({ on: false, others: [] });
    setHistory((was) => ({
      ...was,
      at: Math.max(0, Math.min(was.at + by, was.targets.length - 1)),
    }));
  };
  useGoals((goal) => {
    if (goal.page === "data") visit({ way: goal.way, type: goal.type ?? null });
  });

  // What is in the object.
  const others = comparing.on && view === "table" ? comparing.others : [];
  const isLines = view === "table" || view === "memory";
  const isTree = view === "fields" || view === "json";
  const looked = useAnswer(
    "lookAt",
    isLines && live
      ? {
          type: "lookAt",
          ways: [way, ...others.map((o) => o.way)],
          typeName: type,
          size: Number(size) || null,
        }
      : null,
  );
  const start = { type: "follow", way: attached ? way : "", typeName: type ?? "" } as const;
  const ways = Object.fromEntries([...open].map((w) => [w, true]));
  // Apart: the answer for a graph may lead back to where it was, which has no end as a tree.
  const unfolded = useAnswer(
    "tree",
    isTree && type ? { ...start, levels: 0, turned: ways, once: false } : null,
  );
  const graphed = useAnswer(
    "graph",
    view === "graph" && type ? { ...start, levels, turned, once: true } : null,
  );
  const followed = isTree ? unfolded : graphed;
  // That of another object would mislead. That of this one stays until there is a newer one.
  const first = looked.data?.columns[0];
  const seen =
    first?.way === way && looked.data?.typeId === (typeRow?.id ?? null) ? looked.data : undefined;
  const root = followed.data?.[0];
  const nodes =
    root?.typeName === type && root?.way === (attached ? way : "") ? (followed.data ?? []) : [];
  const tree = isTree ? treeOf(nodes, open) : [];
  const graphPlaces =
    view === "graph"
      ? nodes.map((n) =>
          placesOf(
            n.lines.map((l) => l.line),
            { way: n.way, address: n.address, of: n.typeName },
            `${n.way}:`,
          ),
        )
      : [];
  const lines = seen
    ? placesOf(seen.lines, { way, address: first?.address ?? null, of: type })
    : [];
  const places = isLines
    ? lines
    : isTree
      ? tree.flatMap((row) => row.place ?? [])
      : graphPlaces.flat();
  const place = places.find((p) => p.key === picked);
  const line = place?.line;
  const object = (isLines ? first?.address : root?.address) ?? null;
  const problem = isLines ? looked.problem || first?.problem : followed.problem || root?.problem;

  // A field that was just added wants a name, once it is there.
  const fresh = added === null ? undefined : places.find((p) => p.key === String(added));
  useEffect(() => {
    if (!fresh || fresh.line.field === null) return;
    setAdded(null);
    setPicked(fresh.key);
    setEditing({ key: fresh.key, cell: "name", column: 0 });
  }, [fresh?.key, fresh?.line.field]);

  /** What keeps a field, in the structure it is in or in a new one. */
  const saveField = async (
    of: string | null,
    field: number | null,
    change: { offset: string; name: string; kind: string; size: number; pointsTo: string | null },
  ) => {
    const name = of ?? nextUnnamed(known);
    // The first thing worked out about a global: from now on it has a structure.
    const toldOf = !of && global?.typeName ? global.id : null;
    const done = await act(
      ask({ type: "object", do: "editField", of: name, field, change, global: toldOf }),
    );
    if (done && !of) replace({ way, type: name });
    return done;
  };
  const save = (place: Place, cell: Cell, text: string) => {
    const column = editing?.column ?? 0;
    stopEditing();
    setMistake("");
    const { line, first } = place;
    if (cell === "value") {
      const start = column > 0 ? seen?.columns[column]?.address : null;
      const address = start
        ? (BigInt(`0x${start}`) + BigInt(line.offset)).toString(16).toUpperCase()
        : place.address;
      if (!address || text === (line.values[column] ?? "")) return;
      try {
        act(ask(writeRequest(line, address, text)));
      } catch (error) {
        setMistake((error as Error).message);
      }
      return;
    }
    const change = {
      offset: offsetText(first.offset),
      name: fieldName(place),
      kind: line.kind,
      size: line.size,
      pointsTo: line.typeName,
    };
    if (cell === "name") change.name = text.trim();
    if (cell === "length") change.size = Math.max(1, Number.parseInt(text, 10) || line.size);
    if (cell === "offset") {
      const offset = parseOffset(text);
      if (offset === null) return setMistake("The offset is a number in hexadecimal.");
      change.offset = offsetText(offset);
      if (isLines) setPicked(String(offset));
    }
    if (cell === "type") {
      const to = pointsTo(text);
      change.kind = to === null ? text : "Pointer";
      change.pointsTo = to;
      change.size = known?.kinds.find((k) => k.name === change.kind)?.size ?? line.size;
    }
    saveField(place.of, line.field, change);
  };
  const stopEditing = () => {
    setEditing(null);
    // The keys go on in the list, unless something else was clicked.
    setTimeout(() => {
      if (document.activeElement !== document.body) return;
      viewBox.current?.querySelector<HTMLElement>("[role=listbox], .graph")?.focus();
    });
  };
  const hand: Hand = {
    picked,
    editing,
    known,
    onPick: setPicked,
    onEdit: (key, cell, column = 0) => setEditing({ key, cell, column }),
    onDone: stopEditing,
    onSave: save,
    onOpen: (place) => place.into && visit(place.into),
    onMenu: (event, key, row) =>
      openContextMenu(event, key === undefined ? ["Add field"] : PLACE_MENU, row),
  };
  const edit = (cell: Cell) => place && setEditing({ key: place.key, cell, column: 0 });
  const addField = async () => {
    const all = (
      isLines ? lines.map((p) => p.line) : (root?.lines ?? []).map((l) => l.line)
    ).filter((l) => l.field !== null);
    const end = all.reduce((n, l) => Math.max(n, l.offset + l.size), 0);
    const offset = Math.ceil(end / 4) * 4;
    if (view !== "table") setView("fields");
    const change = {
      offset: offsetText(offset),
      name: "",
      kind: "4 Bytes",
      size: 4,
      pointsTo: null,
    };
    if (await saveField(type, null, change)) setAdded(offset);
  };

  const keep = async (what: Target) => {
    const change = newGlobal(what, known);
    if (await act(ask({ type: "object", do: "editGlobal", id: null, change })))
      setMade(change.name);
  };
  const newType = async (at: string) => {
    const name = nextUnnamed(known);
    if (!(await act(ask({ type: "object", do: "addType", name })))) return;
    if (at) replace({ way: at, type: name });
    else visit({ way: "", type: name });
    setMade(name);
  };
  const compare = (other: string) => {
    if (!other) return;
    if (!way) return visit({ way: other, type });
    setView("table");
    const others = [...comparing.others, { way: other, group: 1 }];
    setComparing({ on: true, others: others.slice(0, 7) });
  };
  /** What the global here is said to be, where that is not how it is seen now. */
  const differs = global && global.typeName !== null && global.typeName !== (type ?? "Unknown");
  const tellGlobal = () => {
    if (!global) return;
    const change: GlobalEdit = { ...editOf(global), typeName: type ?? "Unknown" };
    act(ask({ type: "object", do: "editGlobal", id: global.id, change }));
  };
  const renamed = (from: string, to: string) =>
    setHistory((was) => ({
      ...was,
      targets: was.targets.map((t) => (t.type === from ? { ...t, type: to } : t)),
    }));

  const turnRow = (row: TreeRow) => {
    const next = new Set(open);
    if (!next.delete(row.turn)) next.add(row.turn);
    setOpen(next);
  };
  const addPlace = () => {
    if (!place?.way) return;
    const { line } = place;
    const name = line.name || `+${offsetText(line.offset)}`;
    const { kind, size } = line;
    act(ask({ type: "object", do: "addPlace", way: place.way, name, kind, size }));
  };
  const watch = async (access: Access) => {
    if (!place?.address) return;
    const { address, line } = place;
    if (await act(ask({ type: "watch", address, size: Math.min(line.size, 8), access }))) {
      goTo({ page: "breakpoints" });
    }
  };
  const copy = (text: string | null | undefined) =>
    text && act(navigator.clipboard.writeText(text));
  const focusAddress = () =>
    // Once the menu has gone, which takes the focus with it.
    setTimeout(() => {
      addressBox.current?.focus();
      addressBox.current?.select();
    });
  const into = place?.into;
  const address = place?.address;
  const remove = () =>
    line?.field != null && act(ask({ type: "object", do: "removeField", id: line.field }));

  useCommands(
    "objects",
    [
      { name: "Go back to last object", disabled: history.at === 0, run: () => step(-1) },
      {
        name: "Go forward to next object",
        disabled: history.at >= history.targets.length - 1,
        run: () => step(1),
      },
      { name: "Open object at address…", run: focusAddress },
      ...VIEWS.map(([view, name]) => ({
        name: `See object as ${name.toLowerCase()}`,
        disabled: whyNot(view) !== "",
        run: () => setView(view),
      })),
      {
        name: "Compare objects",
        disabled: !live,
        run: () => {
          setView("table");
          setComparing({ ...comparing, on: true });
        },
      },
      {
        name: "Keep address as global",
        disabled: !way || !!global,
        run: () => keep({ way, type }),
      },
      { name: "Add field", disabled: !(live || type), run: addField },
      {
        name: "Edit value of place",
        listKeys: "Enter",
        disabled: !place?.address,
        run: () => edit("value"),
      },
      { name: "Edit name of place", listKeys: "F2", disabled: !place, run: () => edit("name") },
      {
        name: "Edit type of place",
        disabled: !place || view === "json" || view === "graph",
        run: () => edit("type"),
      },
      {
        name: "Edit offset of place",
        disabled: !place || view === "json" || view === "graph",
        run: () => edit("offset"),
      },
      {
        name: "Edit length of place",
        disabled: !line || !hasLength(line.kind) || view === "json" || view === "graph",
        run: () => edit("length"),
      },
      {
        name: "Open object of place",
        listKeys: "Ctrl+Enter",
        disabled: !into,
        run: () => into && visit(into),
      },
      {
        name: "Compare with object of place",
        disabled: !into,
        run: () => into && compare(into.way),
      },
      { name: "Add place to table", disabled: !place?.way, run: addPlace },
      { name: "Find what writes place", disabled: !address, run: () => watch("write") },
      { name: "Find what accesses place", disabled: !address, run: () => watch("readOrWrite") },
      {
        name: "Show place in memory",
        disabled: !address,
        run: () => address && goTo({ page: "memory", address }),
      },
      {
        name: "Show object in memory",
        disabled: !object,
        run: () => object && goTo({ page: "memory", address: object }),
      },
      { name: "Copy address of place", disabled: !address, run: () => copy(address) },
      { name: "Copy value of place", disabled: !line, run: () => copy(line?.values[0]) },
      { name: "Copy way to place", disabled: !place?.way, run: () => copy(place?.way) },
      { name: "Remove field", listKeys: "Delete", disabled: line?.field == null, run: remove },
    ],
    "data",
  );
  const onKeyDown = (event: KeyboardEvent) => {
    if ((event.target as Element).closest("input, select, button, textarea") || !place) return;
    if (event.key === "Enter" && event.ctrlKey) into && visit(into);
    else if (event.key === "Enter") edit("value");
    else if (event.key === "F2") edit("name");
    else if (event.key === "Delete") remove();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  const empty = !live
    ? type
      ? "This structure has no fields yet. Add one, or enter the address of an object above and name what you see."
      : attached
        ? "Enter any address above to see what is there, or pick something on the left."
        : "Attach to a program, then enter any address above to see what is there."
    : problem
      ? "Nothing can be read there now."
      : "";
  const common = { hand, slot, empty };
  return (
    <Panes
      name="objects"
      page="data"
      labels={["globals and data structures", ""]}
      left={
        <KnownList
          known={known}
          target={target}
          attached={attached && shownPage}
          act={act}
          onOpen={visit}
          onNewType={() => newType("")}
          onKeep={(what) => {
            visit(what);
            keep(what);
          }}
          onCompare={compare}
          onRenamed={renamed}
          made={made}
          onNamed={() => setMade(null)}
        />
      }
      middle={
        <>
          <div className="object-head">
            <button
              type="button"
              className="step"
              title="Back"
              disabled={history.at === 0}
              onClick={() => step(-1)}
            >
              ←
            </button>
            <button
              type="button"
              className="step"
              title="Forward"
              disabled={history.at >= history.targets.length - 1}
              onClick={() => step(1)}
            >
              →
            </button>
            <label className="where">
              Address
              <Address
                key={way}
                box={addressBox}
                way={way}
                onOpen={(to) => visit({ way: to, type })}
              />
            </label>
            <label>
              Structure
              <select
                aria-label="Structure"
                title="What to see the address as"
                value={type ?? ""}
                onChange={(e) => {
                  const chosen = e.target.value;
                  if (chosen === NEW_TYPE) return newType(way);
                  leave();
                  replace({ way, type: chosen || null });
                }}
              >
                <option value="">Not known</option>
                <option value={NEW_TYPE}>New structure</option>
                {known?.types.map((t) => (
                  <option key={t.id} value={t.name}>
                    {t.name}
                  </option>
                ))}
              </select>
            </label>
            {global ? (
              <span className="is-global" title={global.note || undefined}>
                <small>Global</small> {global.name}
                {differs && (
                  <button
                    type="button"
                    title={`The table has ${global.typeName} for it`}
                    onClick={tellGlobal}
                  >
                    Save structure
                  </button>
                )}
              </span>
            ) : (
              way && (
                <button type="button" onClick={() => keep({ way, type })}>
                  Keep as global
                </button>
              )
            )}
          </div>
          <nav className="views" aria-label="Views of the object">
            {VIEWS.map(([v, name, about]) => (
              <button
                key={v}
                type="button"
                title={whyNot(v) || about}
                disabled={whyNot(v) !== ""}
                aria-current={v === view ? "page" : undefined}
                onClick={() => {
                  setView(v);
                  setPicked(null);
                  setEditing(null);
                }}
              >
                {name}
              </button>
            ))}
            <span className="gap" />
            <span className="slot" ref={setSlot} />
          </nav>
          {(mistake || problem) && (
            <div className="object-problem">
              <Problem text={mistake || problem} />
            </div>
          )}
          {/* biome-ignore lint/a11y/noStaticElementInteractions: takes the keys of its places */}
          <div className="object-view" ref={viewBox} onKeyDown={onKeyDown}>
            {view === "table" && (
              <Places
                {...common}
                // What was remembered is of this object.
                key={way}
                places={lines}
                view={seen}
                size={size}
                onSize={setSize}
                comparing={{ ...comparing, on: comparing.on && live }}
                onComparing={setComparing}
                same={
                  known?.globals.filter((g) => type && g.typeName === type && g.way !== way) ?? []
                }
              />
            )}
            {view === "memory" &&
              (object && seen ? (
                <MemoryView
                  hand={hand}
                  slot={slot}
                  address={object}
                  size={seen.size}
                  places={lines}
                  shown={shownPage}
                  typedSize={size}
                  onSize={setSize}
                />
              ) : (
                <p className="empty">{empty}</p>
              ))}
            {view === "fields" && (
              <FieldsView {...common} rows={tree} onTurn={turnRow} onAddField={addField} />
            )}
            {view === "json" && (
              <JsonView
                {...common}
                act={act}
                rows={root?.address ? tree : []}
                onTurn={turnRow}
                onOpenAll={() => {
                  const closed = tree.filter((r) => r.canOpen && !r.isOpen);
                  setOpen(new Set([...open, ...closed.map((r) => r.turn)]));
                }}
                onCloseAll={() => setOpen(new Set())}
              />
            )}
            {view === "graph" && (
              <GraphView
                hand={hand}
                slot={slot}
                nodes={nodes}
                places={graphPlaces}
                levels={levels}
                onLevels={setLevels}
                onTurn={(ways, on) =>
                  setTurned({ ...turned, ...Object.fromEntries(ways.map((w) => [w, on])) })
                }
                onVisit={visit}
              />
            )}
            {view === "find" && (
              <FindValueView
                key={way}
                way={way}
                attached={attached}
                act={act}
                onOpen={(to) => {
                  setView("table");
                  visit(to);
                }}
              />
            )}
          </div>
        </>
      }
    />
  );
}

/** Where the object is, typed to the end before it is looked for. */
function Address(props: {
  box: React.RefObject<HTMLInputElement | null>;
  way: string;
  onOpen: (way: string) => void;
}) {
  const [text, setText] = useState(props.way);
  return (
    <input
      ref={props.box}
      className="mono"
      aria-label="Address of the object"
      placeholder="1F30A0, game.exe+10 or [game.exe+10]+8"
      spellCheck={false}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={(e) => onEnter(e, () => props.onOpen(text.trim()))}
    />
  );
}
