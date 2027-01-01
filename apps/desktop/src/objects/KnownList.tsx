/** The left of the page Data: what the table knows, and where one may start looking. */

import { type ReactNode, useEffect, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, openWindow, useAnswer } from "../engine";
import { Head } from "../Field";
import { List } from "../List";
import type { Items } from "../Menu";
import { openContextMenu } from "../openContextMenu";
import type { GlobalRow, KnownView, SuggestedRow, TypeRow } from "../protocolTools";
import { TextBox } from "../TextBox";
import { editOf, type Target } from "./model";

type Part = "globals" | "unnamed" | "types" | "suggested";

type Row =
  | { head: Part; title: string; count: number | null; add?: () => void; adds?: string }
  | { global: GlobalRow }
  | { type: TypeRow }
  | { suggested: SuggestedRow }
  | { note: string; of: Part };

const keyOf = (row: Row) => {
  if ("head" in row) return row.head;
  if ("global" in row) return `g${row.global.id}`;
  if ("type" in row) return `t${row.type.id}`;
  if ("suggested" in row) return `s${row.suggested.way}`;
  return `n${row.of}`;
};

const NEW: Items = ["New global…", "New data structure"];
const GLOBAL_MENU: Items = [
  ["Open", "Open chosen global or structure"],
  ["Rename", "Rename global or structure"],
  ["Edit…", "Edit global…"],
  ["Compare with it", "Compare with chosen object"],
  null,
  ["Delete", "Delete global or structure"],
  null,
  ...NEW,
];
const TYPE_MENU: Items = [
  ["Open", "Open chosen global or structure"],
  ["See this address as it", "See address as chosen structure"],
  ["Rename", "Rename global or structure"],
  ["Compare with one of it", "Compare with chosen object"],
  null,
  ["Delete", "Delete global or structure"],
  null,
  ...NEW,
];
const SUGGESTED_MENU: Items = [
  ["Open", "Open chosen global or structure"],
  ["Keep as a global", "Keep suggestion as global"],
  ["Compare with it", "Compare with chosen object"],
];

export function KnownList(props: {
  known: KnownView | undefined;
  /** What is in the boxes above the object. */
  target: Target;
  attached: boolean;
  act: Act;
  onOpen: (target: Target) => void;
  onNewType: () => void;
  onKeep: (target: Target) => void;
  onCompare: (way: string) => void;
  onRenamed: (from: string, to: string) => void;
  /** The name of something that was just made, which wants a better one. */
  made: string | null;
  onNamed: () => void;
}) {
  const { known, target, attached, act, onOpen, onNewType, onCompare } = props;
  const [filter, setFilter] = useState("");
  // The suggested ones read the code of the program, so not before they are asked for.
  const [closed, setClosed] = useState<ReadonlySet<Part>>(new Set(["suggested"]));
  const [picked, setPicked] = useState<string>("");
  const [renaming, setRenaming] = useState<string | null>(null);
  const suggesting = attached && !closed.has("suggested");
  useEffect(() => {
    if (suggesting) act(ask({ type: "object", do: "suggest" }));
  }, [suggesting]);
  const { data: suggested } = useAnswer(
    "suggested",
    suggesting ? { type: "suggested" } : null,
    500,
  );
  const newGlobal = () => act(openWindow({ type: "global", id: null }));

  const words = filter.toLowerCase().split(/\s+/);
  const fits = (text: string) => words.every((w) => text.toLowerCase().includes(w));
  const globals = (known?.globals ?? []).filter((g) => fits(`${g.name} ${g.note}`));
  const types = (known?.types ?? []).filter((t) => fits(t.name));
  const found = (suggested?.rows ?? []).filter((s) => fits(s.place));
  const rows: Row[] = [];
  const part = (head: Row & { head: Part }, of: Row[], none: string) => {
    rows.push(head);
    if (closed.has(head.head)) return;
    if (of.length > 0) rows.push(...of);
    else rows.push({ note: filter.trim() ? "Nothing fits that" : none, of: head.head });
  };
  part(
    {
      head: "globals",
      title: "Globals",
      count: globals.length,
      add: newGlobal,
      adds: "New global…",
    },
    globals.map((global) => ({ global })),
    "None yet",
  );
  const named = types.filter((t) => !t.unnamed);
  const unnamed = types.filter((t) => t.unnamed);
  part(
    {
      head: "types",
      title: "Data structures",
      count: named.length,
      add: onNewType,
      adds: "New data structure",
    },
    named.map((type) => ({ type })),
    "None yet",
  );
  if (unnamed.length > 0) {
    part(
      { head: "unnamed", title: "Unnamed structures", count: unnamed.length },
      unnamed.map((type) => ({ type })),
      "",
    );
  }
  part(
    {
      head: "suggested",
      title: "Suggested globals",
      count: suggested && !suggested.running && suggesting ? found.length : null,
    },
    found.map((suggested) => ({ suggested })),
    !attached
      ? "Attach to a program first"
      : !suggested || suggested.running
        ? "Reading the program's code…"
        : "None found",
  );

  const made = rows.find(
    (row) =>
      ("global" in row && row.global.name === props.made) ||
      ("type" in row && row.type.name === props.made),
  );
  const madeKey = props.made !== null && made ? keyOf(made) : null;
  useEffect(() => {
    if (madeKey === null) return;
    setPicked(madeKey);
    setRenaming(madeKey);
    props.onNamed();
  }, [madeKey]);
  // Else what was made would not show.
  useEffect(() => {
    if (props.made === null) return;
    setFilter("");
    setClosed((was) => new Set([...was].filter((p) => p === "suggested")));
  }, [props.made]);

  const open = (row: Row) => {
    if ("global" in row) {
      const { way, typeName } = row.global;
      onOpen({ way, type: typeName });
    }
    if ("type" in row) onOpen({ way: row.type.way ?? "", type: row.type.name });
    if ("suggested" in row) onOpen({ way: row.suggested.way, type: null });
  };
  const toggle = (which: Part) => {
    const next = new Set(closed);
    if (!next.delete(which)) next.add(which);
    setClosed(next);
  };
  const isGlobal = known?.globals.some((g) => g.way === target.way);
  const isOpen = (row: Row) => {
    if ("global" in row) return row.global.way === target.way;
    if ("type" in row) return !isGlobal && target.type === row.type.name;
    if ("suggested" in row) return !isGlobal && target.way === row.suggested.way;
    return false;
  };
  const chosen = rows.find((row) => keyOf(row) === picked);
  const global = chosen && "global" in chosen ? chosen.global : undefined;
  const type = chosen && "type" in chosen ? chosen.type : undefined;
  const suggestion = chosen && "suggested" in chosen ? chosen.suggested : undefined;
  const remove = () => {
    if (global) act(ask({ type: "object", do: "removeGlobal", id: global.id }));
    if (type) act(ask({ type: "object", do: "removeType", id: type.id }));
  };
  const rename = async (row: Row, text: string) => {
    setRenaming(null);
    const name = text.trim();
    if (!name) return;
    if ("global" in row && name !== row.global.name) {
      const change = { ...editOf(row.global), name };
      act(ask({ type: "object", do: "editGlobal", id: row.global.id, change }));
    }
    if ("type" in row && name !== row.type.name) {
      const { id, name: old } = row.type;
      if (await act(ask({ type: "object", do: "renameType", id, name }))) {
        props.onRenamed(old, name);
      }
    }
  };
  const way = global?.way ?? type?.way ?? suggestion?.way;

  useCommands(
    "known",
    [
      { name: "New global…", run: newGlobal },
      { name: "New data structure", run: onNewType },
      {
        name: "Open chosen global or structure",
        listKeys: "Enter",
        disabled: !(global || type || suggestion),
        run: () => chosen && open(chosen),
      },
      {
        name: "Rename global or structure",
        listKeys: "F2",
        disabled: !(global || type),
        run: () => setRenaming(picked),
      },
      {
        name: "Edit global…",
        disabled: !global,
        run: () => global && act(openWindow({ type: "global", id: global.id })),
      },
      {
        name: "See address as chosen structure",
        disabled: !type || !target.way,
        run: () => type && onOpen({ way: target.way, type: type.name }),
      },
      {
        name: "Delete global or structure",
        listKeys: "Delete",
        disabled: !(global || type),
        run: remove,
      },
      { name: "Compare with chosen object", disabled: !way, run: () => way && onCompare(way) },
      {
        name: "Keep suggestion as global",
        disabled: !suggestion,
        run: () => suggestion && props.onKeep({ way: suggestion.way, type: null }),
      },
    ],
    "data",
  );

  const line = (row: Row): ReactNode => {
    if ("head" in row) {
      return (
        <>
          <svg
            className={closed.has(row.head) ? "chevron" : "chevron open"}
            viewBox="0 0 10 10"
            aria-hidden="true"
          >
            <path d="M3 1.5 7 5 3 8.5" />
          </svg>
          <span>{row.title}</span>
          <small>{row.count?.toLocaleString()}</small>
          {row.add && (
            <button type="button" title={row.adds} aria-label={row.adds} onClick={row.add}>
              +
            </button>
          )}
        </>
      );
    }
    if (keyOf(row) === renaming && ("global" in row || "type" in row)) {
      return (
        <TextBox
          label="Name"
          start={"global" in row ? row.global.name : row.type.name}
          onSave={(name) => rename(row, name)}
          onCancel={() => setRenaming(null)}
        />
      );
    }
    if ("global" in row) {
      const g = row.global;
      return (
        <>
          <span title={`${g.way}\n${g.note}`}>{g.name}</span>
          <small className={g.typeName ? undefined : "mono"}>
            {g.typeName === "Unknown" ? "not known yet" : (g.typeName ?? g.value ?? "??")}
          </small>
        </>
      );
    }
    if ("type" in row) {
      const t = row.type;
      return (
        <>
          <span title={t.way ?? undefined}>{t.name}</span>
          <small>{t.fields === 1 ? "1 field" : `${t.fields} fields`}</small>
        </>
      );
    }
    if ("suggested" in row) {
      return (
        <>
          <span className="mono" title={row.suggested.way}>
            {row.suggested.place}
          </span>
          <small title="Places in the code that use it">used {row.suggested.uses}×</small>
        </>
      );
    }
    return <span className="dim">{row.note}</span>;
  };

  return (
    <>
      <Head title="Data" />
      <div className="bar">
        <input
          aria-label="Find a global or structure"
          placeholder="Find a global or structure"
          spellCheck={false}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
      </div>
      <List
        label="Globals and data structures"
        count={rows.length}
        at={(row) => rows[row]}
        keyOf={keyOf}
        isPicked={(row) =>
          !("head" in row || "note" in row) && (keyOf(row) === picked || isOpen(row))
        }
        onPick={(row, _, how) => {
          setPicked(keyOf(row));
          // Arrows pass over a heading without folding it.
          if ("head" in row) {
            if ("type" in how && how.type === "click") toggle(row.head);
          } else if (!isOpen(row) && "type" in how) open(row);
        }}
        // A double click: Enter is below.
        onOpen={(row) => ("global" in row || "type" in row) && setRenaming(keyOf(row))}
        onKey={(event, at) => {
          const row = rows[at];
          if (!row) return false;
          if (event.key === "Enter") {
            if ("head" in row) toggle(row.head);
            else open(row);
          } else if (event.key === "F2" && ("global" in row || "type" in row)) {
            setRenaming(keyOf(row));
          } else if (event.key === "Delete" && (global || type)) remove();
          else return false;
          return true;
        }}
        onMenu={(event, row, element) =>
          openContextMenu(
            event,
            !row || "head" in row || "note" in row
              ? NEW
              : "global" in row
                ? GLOBAL_MENU
                : "type" in row
                  ? TYPE_MENU
                  : SUGGESTED_MENU,
            element,
          )
        }
        classOf={(row) => ("head" in row ? "part" : "known")}
      >
        {line}
      </List>
    </>
  );
}
