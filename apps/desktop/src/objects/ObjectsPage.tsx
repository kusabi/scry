import { useContext, useRef, useState } from "react";
import { useCommands } from "../commands";
import { PageShown } from "../Drawn";
import { type Act, ask, useAnswer } from "../engine";
import { Head, onEnter, Problem, Segments, Switch } from "../Field";
import { goTo, useGoals } from "../go";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { ObjectLine } from "../protocolTools";
import { FindValueView } from "./FindValueView";
import { GlobalForm, PlaceForm, TypeForm } from "./Inspector";
import { KnownList } from "./KnownList";
import { addressAt, inside, nextUnnamed, placeWay, subjectOf, type Target } from "./model";
import { differs, Places } from "./Places";

type View = "object" | "compare" | "find";
const VIEWS: [View, string, string][] = [
  ["object", "Object", "The places of one object"],
  ["compare", "Compare", "Several objects side by side"],
  ["find", "Find value", "Paths from the object to a value"],
];
/** As many as the engine compares. */
const MOST_COLUMNS = 8;
const NOWHERE: Target = { way: "", type: null };
const NEW_TYPE = "+";

/** The globals and types that the table knows, and what is in the objects of the program. */
export function ObjectsPage({ attached, act }: { attached: boolean; act: Act }) {
  const shownPage = useContext(PageShown);
  const { data: known } = useAnswer("known", { type: "known" }, 500);
  /** Where the user has been, and which of them is shown. */
  const [history, setHistory] = useState<{ targets: Target[]; at: number }>({
    targets: [NOWHERE],
    at: 0,
  });
  const target = history.targets[history.at] ?? NOWHERE;
  const { way, type, global } = subjectOf(target, known);
  const typeRow = known?.types.find((t) => t.name === type);

  const [view, setView] = useState<View>("object");
  const [others, setOthers] = useState<string[]>([]);
  const [size, setSize] = useState("");
  const [onlyDifferent, setOnlyDifferent] = useState(false);
  /** The offset of the chosen place. */
  const [picked, setPicked] = useState<number | null>(null);
  /** A global or field that is being made. */
  const [draft, setDraft] = useState<"field" | { address: string } | null>(null);
  /** The name of a global that was just saved: it is opened once the table has it. */
  const [awaited, setAwaited] = useState<string | null>(null);
  const valueBox = useRef<HTMLInputElement>(null);
  const nameBox = useRef<HTMLInputElement>(null);
  const addressBox = useRef<HTMLInputElement>(null);

  const leave = () => {
    setPicked(null);
    setDraft(null);
    setSize("");
  };
  const visit = (to: Target) => {
    leave();
    // Other objects stay only while they are of the same kind.
    if (subjectOf(to, known).type !== type) setOthers([]);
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
    setOthers([]);
    setHistory((was) => ({
      ...was,
      at: Math.max(0, Math.min(was.at + by, was.targets.length - 1)),
    }));
  };
  useGoals((goal) => {
    if (goal.page !== "objects") return;
    setView("object");
    visit({ way: goal.way, type: null });
  });
  const saved = awaited === null ? undefined : known?.globals.find((g) => g.name === awaited);
  if (saved) {
    setAwaited(null);
    visit({ global: saved.id });
  }

  const ways = view === "compare" ? [way, ...others] : [way];
  const { data, problem, fresh } = useAnswer(
    "lookAt",
    way || type ? { type: "lookAt", ways, typeName: type, size: Number(size) || null } : null,
  );
  // That of another object would mislead.
  const seen = fresh ? data : undefined;
  const all = seen?.lines ?? [];
  const lines =
    view === "compare" && onlyDifferent && seen ? all.filter((l) => differs(seen, l)) : all;
  const line = all.find((l) => l.offset === picked);
  const items = line?.field != null ? all.filter((l) => l.field === line.field) : [];
  const object = seen?.columns[0]?.address ?? null;
  const into = line ? inside(way, line) : null;
  const end = all
    .filter((l) => l.field !== null)
    .reduce((n, l) => Math.max(n, l.offset + l.size), 0);

  const newGlobal = (address?: string) => {
    setPicked(null);
    setDraft({ address: address ?? (global ? "" : way.replace(/^\[(.*)\]$/, "$1")) });
  };
  const newType = async () => {
    const name = nextUnnamed(known);
    if (await act(ask({ type: "object", do: "addType", name }))) {
      visit({ way: "", type: name });
    }
  };
  const compare = (other: string) => {
    if (!other) return;
    setView("compare");
    if (!way) visit({ way: other, type });
    else if (others.length < MOST_COLUMNS - 1) setOthers([...others, other]);
  };
  /** Another type for what is open. */
  const asType = async (chosen: string) => {
    let name = chosen || null;
    if (chosen === NEW_TYPE) {
      name = nextUnnamed(known);
      if (!(await act(ask({ type: "object", do: "addType", name })))) return;
    }
    leave();
    if (!global) return replace({ way, type: name });
    const change = {
      name: global.name,
      address: "",
      typeName: name ?? "Unknown",
      pointer: global.pointer,
      kind: global.kind,
      note: global.note,
    };
    act(ask({ type: "object", do: "editGlobal", id: global.id, change }));
  };
  const renamed = (from: string, to: string) =>
    setHistory((was) => ({
      ...was,
      targets: was.targets.map((t) => ("type" in t && t.type === from ? { ...t, type: to } : t)),
    }));
  const fieldSaved = (offset: number, made: string | null) => {
    setDraft(null);
    setPicked(offset);
    // The first thing worked out about it: from now on it has a type, still without a name.
    if (!made) return;
    if (!global) return replace({ way, type: made });
    const change = {
      name: global.name,
      address: "",
      typeName: made,
      pointer: global.pointer,
      kind: global.kind,
      note: global.note,
    };
    act(ask({ type: "object", do: "editGlobal", id: global.id, change }));
  };

  const address = line && object ? addressAt(object, line.offset) : null;
  const addPlace = () => {
    if (!line || !way) return;
    act(
      ask({
        type: "object",
        do: "addPlace",
        way: placeWay(way, line.offset),
        name: line.name || `+${line.offset.toString(16).toUpperCase()}`,
        kind: line.kind,
        size: line.size,
      }),
    );
  };
  const focus = (box: React.RefObject<HTMLInputElement | null>) =>
    // Once the menu has gone, which takes the focus with it.
    setTimeout(() => {
      box.current?.focus();
      box.current?.select();
    });
  const addField = () => {
    setView("object");
    setPicked(null);
    setDraft("field");
    focus(nameBox);
  };
  const remove = () =>
    line?.field != null && act(ask({ type: "object", do: "removeField", id: line.field }));
  const copy = (text: string | null | undefined) =>
    text && act(navigator.clipboard.writeText(text));

  useCommands(
    "objects",
    [
      { name: "Go back to last object", disabled: history.at === 0, run: () => step(-1) },
      {
        name: "Go forward to next object",
        disabled: history.at >= history.targets.length - 1,
        run: () => step(1),
      },
      { name: "Open object at address…", run: () => focus(addressBox) },
      { name: "Compare objects", run: () => setView("compare") },
      { name: "Find value in object", run: () => setView("find") },
      { name: "Add field", disabled: !(way || type), run: addField },
      {
        name: "Edit value of place",
        disabled: !line || !object,
        run: () => focus(valueBox),
      },
      { name: "Edit field of place", disabled: !line, run: () => focus(nameBox) },
      {
        name: "Open object of place",
        listKeys: "Enter",
        disabled: !into,
        run: () => into && visit(into),
      },
      {
        name: "Compare with object of place",
        disabled: !into,
        run: () => into && "way" in into && compare(into.way),
      },
      { name: "Add place to table", disabled: !line || !way, run: addPlace },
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
      {
        name: "Copy way to place",
        disabled: !line || !way,
        run: () => line && copy(placeWay(way, line.offset)),
      },
      { name: "Remove field", disabled: line?.field == null, run: remove },
    ],
    "objects",
  );

  const title = global?.name ?? typeRow?.name ?? "Object";
  const places = (
    <Places
      lines={lines}
      view={seen}
      picked={picked}
      compare={view === "compare"}
      onPick={(l: ObjectLine) => {
        setDraft(null);
        setPicked(l.offset);
      }}
      onOpen={(l) => {
        const to = inside(way, l);
        if (to) visit(to);
        else focus(valueBox);
      }}
      onMenu={(event, l, row) =>
        openContextMenu(
          event,
          l
            ? [
                ["Edit value", "Edit value of place"],
                ["Edit field", "Edit field of place"],
                ["Open what is there", "Open object of place"],
                ["Compare with what is there", "Compare with object of place"],
                null,
                ["Add to table", "Add place to table"],
                ["Show in memory", "Show place in memory"],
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
              ]
            : ["Add field"],
          row,
        )
      }
      onRemoveColumn={(at) => setOthers(others.filter((_, i) => i !== at - 1))}
      empty={
        way || type
          ? type && !way
            ? "This type has no fields yet. Enter the address of one of them above, or add a field."
            : ""
          : "Open a global or type on the left, or enter an address above."
      }
    />
  );

  return (
    <Panes
      name="objects"
      page="objects"
      labels={["globals and types", "the details"]}
      left={
        <KnownList
          known={known}
          target={target}
          attached={attached && shownPage}
          act={act}
          onOpen={visit}
          onNewGlobal={newGlobal}
          onNewType={newType}
          onCompare={compare}
        />
      }
      middle={
        <>
          <Head title={title}>
            <button type="button" title="Back" disabled={history.at === 0} onClick={() => step(-1)}>
              ←
            </button>
            <button
              type="button"
              title="Forward"
              disabled={history.at >= history.targets.length - 1}
              onClick={() => step(1)}
            >
              →
            </button>
            <Segments label="View" options={VIEWS} value={view} onChange={setView} />
          </Head>
          <div className="bar">
            <Address
              key={way}
              box={addressBox}
              way={way}
              onOpen={(to) => visit({ way: to, type })}
            />
            <select
              aria-label="See it as"
              title="The type to see it as"
              value={type ?? ""}
              onChange={(e) => asType(e.target.value)}
            >
              <option value="">No type</option>
              <option value={NEW_TYPE}>A new type</option>
              {known?.types.map((t) => (
                <option key={t.id} value={t.name}>
                  {t.name}
                </option>
              ))}
            </select>
            {view !== "find" && (
              <input
                className="bytes"
                aria-label="Bytes to look at"
                title="Bytes to look at"
                placeholder={seen ? String(seen.size) : "Bytes"}
                value={size}
                onChange={(e) => setSize(e.target.value.replace(/\D/g, ""))}
              />
            )}
          </div>
          {view === "compare" && (
            <Compare
              count={others.length + 1}
              onAdd={compare}
              same={
                known?.globals.filter((g) => type && g.typeName === type && g.way !== way) ?? []
              }
              onAddAll={(more) =>
                setOthers([...new Set([...others, ...more])].slice(0, MOST_COLUMNS - 1))
              }
              onlyDifferent={onlyDifferent}
              onOnlyDifferent={setOnlyDifferent}
            />
          )}
          <Problem text={problem} />
          {seen?.columns.map(
            (c, i) =>
              c.problem &&
              c.way && (
                <p className="notice" key={i}>
                  {c.way}: {c.problem}
                </p>
              ),
          )}
          {view === "find" ? (
            <FindValueView
              key={way}
              way={way}
              attached={attached}
              act={act}
              onOpen={(to) => {
                setView("object");
                visit(to);
              }}
            />
          ) : (
            places
          )}
        </>
      }
      right={
        typeof draft === "object" && draft ? (
          <GlobalForm
            key={`new/${draft.address}`}
            global={undefined}
            start={{ address: draft.address, type, pointer: /^\[.*\]$/.test(way) || !way }}
            known={known}
            act={act}
            onSaved={setAwaited}
            onCancel={() => setDraft(null)}
          />
        ) : line || draft === "field" ? (
          <PlaceForm
            key={`${way}/${type}/${draft === "field" ? "new" : picked}`}
            line={draft === "field" ? undefined : line}
            items={draft === "field" ? [] : items}
            end={Math.ceil(end / 4) * 4}
            object={object}
            type={type}
            known={known}
            act={act}
            valueBox={valueBox}
            nameBox={nameBox}
            onSaved={fieldSaved}
          />
        ) : (
          <>
            {global && (
              <GlobalForm
                key={JSON.stringify([global.id, global.name, global.address, global.typeName])}
                global={global}
                start={{ address: "", type: null, pointer: false }}
                known={known}
                act={act}
                onSaved={() => {}}
                onCancel={() => {}}
              />
            )}
            {typeRow && (
              <TypeForm
                key={`${typeRow.id}/${typeRow.name}`}
                type={typeRow}
                act={act}
                onRenamed={renamed}
                onOpen={visit}
              />
            )}
            {!global && !typeRow && (
              <>
                <Head title="Details" />
                <div className="fields">
                  <p className="empty">Choose a place of the object to name it or change it.</p>
                </div>
                {way && (
                  <div className="actions control">
                    <button type="button" className="grow" onClick={() => newGlobal()}>
                      Keep as a global
                    </button>
                  </div>
                )}
              </>
            )}
          </>
        )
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
      placeholder="Address or path, such as [game.exe+10]"
      spellCheck={false}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={(e) => onEnter(e, () => props.onOpen(text.trim()))}
    />
  );
}

/** What is compared with the object. */
function Compare(props: {
  count: number;
  onAdd: (way: string) => void;
  /** Globals of the same type. */
  same: { way: string }[];
  onAddAll: (ways: string[]) => void;
  onlyDifferent: boolean;
  onOnlyDifferent: (to: boolean) => void;
}) {
  const [text, setText] = useState("");
  const full = props.count >= MOST_COLUMNS;
  const add = () => {
    props.onAdd(text.trim());
    setText("");
  };
  return (
    <div className="bar">
      <input
        className="mono"
        aria-label="Address of another object"
        placeholder="Address of another object"
        spellCheck={false}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => onEnter(e, add)}
      />
      <button type="button" disabled={full || !text.trim()} onClick={add}>
        Add
      </button>
      {props.same.length > 0 && (
        <button
          type="button"
          title="The other globals of this type"
          disabled={full}
          onClick={() => props.onAddAll(props.same.map((g) => g.way))}
        >
          Add globals
        </button>
      )}
      <Switch label="Only differences" on={props.onlyDifferent} onChange={props.onOnlyDifferent} />
    </div>
  );
}
