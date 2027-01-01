/** The left of the page Objects: globals, types and suggested globals. */

import { type ReactNode, useEffect, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, useAnswer } from "../engine";
import { Head } from "../Field";
import { List } from "../List";
import { openContextMenu } from "../openContextMenu";
import type { GlobalRow, KnownView, SuggestedRow, TypeRow } from "../protocolTools";
import type { Target } from "./model";

type Part = "globals" | "unnamed" | "types" | "suggested";

type Row =
  | { head: Part; title: string; count: number | null }
  | { global: GlobalRow }
  | { type: TypeRow }
  | { suggested: SuggestedRow }
  | { note: string };

const keyOf = (row: Row) => {
  if ("head" in row) return row.head;
  if ("global" in row) return `g${row.global.id}`;
  if ("type" in row) return `t${row.type.id}`;
  if ("suggested" in row) return `s${row.suggested.way}`;
  return row.note;
};

/** Where a suggested global is: its way without the brackets around it. */
export const pointerOf = (row: SuggestedRow) => row.way.replace(/^\[(.*)\]$/, "$1");

export function KnownList(props: {
  known: KnownView | undefined;
  target: Target;
  attached: boolean;
  act: Act;
  onOpen: (target: Target) => void;
  onNewGlobal: (address?: string) => void;
  onNewType: () => void;
  onCompare: (way: string) => void;
}) {
  const { known, target, attached, act, onOpen, onNewGlobal, onNewType, onCompare } = props;
  const [filter, setFilter] = useState("");
  // The suggested ones read the code of the program, so not before they are asked for.
  const [closed, setClosed] = useState<ReadonlySet<Part>>(new Set(["suggested"]));
  const [picked, setPicked] = useState<string>("");
  const suggesting = attached && !closed.has("suggested");
  useEffect(() => {
    if (suggesting) act(ask({ type: "object", do: "suggest" }));
  }, [suggesting]);
  const { data: suggested } = useAnswer(
    "suggested",
    suggesting ? { type: "suggested" } : null,
    500,
  );

  const words = filter.toLowerCase().split(/\s+/);
  const fits = (text: string) => words.every((w) => text.toLowerCase().includes(w));
  const globals = (known?.globals ?? []).filter((g) => fits(`${g.name} ${g.note}`));
  const types = (known?.types ?? []).filter((t) => fits(t.name));
  const found = (suggested?.rows ?? []).filter((s) => fits(s.place));
  const rows: Row[] = [];
  const part = (head: Part, title: string, count: number | null, of: Row[]) => {
    rows.push({ head, title, count });
    if (!closed.has(head)) rows.push(...of);
  };
  part(
    "globals",
    "Globals",
    globals.length,
    globals.map((global) => ({ global })),
  );
  const named = types.filter((t) => !t.unnamed);
  const unnamed = types.filter((t) => t.unnamed);
  part(
    "types",
    "Types",
    named.length,
    named.map((type) => ({ type })),
  );
  if (unnamed.length > 0) {
    part(
      "unnamed",
      "Types without a name",
      unnamed.length,
      unnamed.map((type) => ({ type })),
    );
  }
  part(
    "suggested",
    "Suggested globals",
    suggested && !suggested.running ? found.length : null,
    !attached
      ? [{ note: "Attach to a program first" }]
      : !suggested || suggested.running
        ? [{ note: "Reading the program's code…" }]
        : found.length === 0
          ? [{ note: "None found" }]
          : found.map((s) => ({ suggested: s })),
  );

  const open = (row: Row) => {
    if ("global" in row) onOpen({ global: row.global.id });
    if ("type" in row) onOpen({ way: row.type.way ?? "", type: row.type.name });
    if ("suggested" in row) onOpen({ way: row.suggested.way, type: null });
  };
  const toggle = (which: Part) => {
    const next = new Set(closed);
    if (!next.delete(which)) next.add(which);
    setClosed(next);
  };
  const isOpen = (row: Row) => {
    if ("global" in row) return "global" in target && target.global === row.global.id;
    if ("type" in row) return !("global" in target) && target.type === row.type.name;
    if ("suggested" in row) return !("global" in target) && target.way === row.suggested.way;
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
  const way = global?.way ?? type?.way ?? suggestion?.way;

  useCommands(
    "known",
    [
      { name: "New global", run: () => onNewGlobal() },
      { name: "New type", run: onNewType },
      {
        name: "Open chosen global or type",
        listKeys: "Enter",
        disabled: !(global || type || suggestion),
        run: () => chosen && open(chosen),
      },
      {
        name: "Delete global or type",
        listKeys: "Delete",
        disabled: !(global || type),
        run: remove,
      },
      { name: "Compare with chosen object", disabled: !way, run: () => way && onCompare(way) },
      {
        name: "Make global of suggestion",
        disabled: !suggestion,
        run: () => suggestion && onNewGlobal(pointerOf(suggestion)),
      },
    ],
    "objects",
  );

  const line = (row: Row): ReactNode => {
    if ("head" in row) {
      return (
        <>
          <span className="part">
            <span className="fold">{closed.has(row.head) ? "▸" : "▾"}</span>
            {row.title}
          </span>
          <small>{row.count?.toLocaleString()}</small>
        </>
      );
    }
    if ("global" in row) {
      const g = row.global;
      return (
        <>
          <span title={`${g.way}\n${g.note}`}>{g.name}</span>
          <small className={g.typeName ? undefined : "mono"}>{g.typeName ?? g.value ?? "?"}</small>
        </>
      );
    }
    if ("type" in row) {
      const t = row.type;
      return (
        <>
          <span className={t.unnamed ? "unnamed" : undefined} title={t.way ?? undefined}>
            {t.name}
          </span>
          <small>{t.fields}</small>
        </>
      );
    }
    if ("suggested" in row) {
      return (
        <>
          <span className="mono" title={row.suggested.way}>
            {row.suggested.place}
          </span>
          <small title="Places in the code that use it">{row.suggested.uses}×</small>
        </>
      );
    }
    return <span className="dim">{row.note}</span>;
  };

  return (
    <>
      <Head title="Objects" />
      <div className="bar">
        <input
          aria-label="Find a global or type"
          placeholder="Find a global or type"
          spellCheck={false}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
      </div>
      <List
        label="Globals and types"
        count={rows.length}
        at={(row) => rows[row]}
        keyOf={keyOf}
        isPicked={(row) => keyOf(row) === picked || isOpen(row)}
        onPick={(row, _, how) => {
          setPicked(keyOf(row));
          // Arrows pass over a heading without folding it.
          if (!("head" in row)) open(row);
          else if (!("key" in how)) toggle(row.head);
        }}
        onOpen={(row) => ("head" in row ? toggle(row.head) : open(row))}
        onKey={(event) => {
          if (event.key !== "Delete" || !(global || type)) return false;
          remove();
          return true;
        }}
        onMenu={(event, row, element) =>
          openContextMenu(
            event,
            row && "suggested" in row
              ? [
                  ["Open", "Open chosen global or type"],
                  ["Make it a global…", "Make global of suggestion"],
                  ["Compare with it", "Compare with chosen object"],
                ]
              : row && ("global" in row || "type" in row)
                ? [
                    ["Open", "Open chosen global or type"],
                    ["Compare with it", "Compare with chosen object"],
                    null,
                    ["Delete", "Delete global or type"],
                    null,
                    "New global",
                    "New type",
                  ]
                : ["New global", "New type"],
            element,
          )
        }
        style={{ "--columns": "minmax(0, 1fr) auto" } as React.CSSProperties}
      >
        {line}
      </List>
      <div className="actions control">
        <button type="button" className="grow" onClick={() => onNewGlobal()}>
          New global
        </button>
        <button type="button" className="grow" onClick={onNewType}>
          New type
        </button>
      </div>
    </>
  );
}
