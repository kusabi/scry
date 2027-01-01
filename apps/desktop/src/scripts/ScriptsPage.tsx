import { type KeyboardEvent, useRef, useState } from "react";
import { namesStarting, useCommands } from "../commands";
import { type Act, ask, useAnswer } from "../engine";
import { Head, onEnter, Problem } from "../Field";
import { useGoals } from "../go";
import { List } from "../List";
import type { Items } from "../Menu";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { GroupRow, Status, TextOf } from "../protocol";
import { Console } from "./Console";
import { setKeeper } from "./drafts";
import { Editor, type EditorHandle } from "./Editor";
import { Written } from "./Written";
import { HELP } from "./words";

const START = "[ENABLE]\n\n[DISABLE]\n";
const EDIT_MENU: Items = [
  ["Check for mistakes", "Check script"],
  null,
  ["Comment in or out", "Comment script lines"],
  ["Find and replace…", "Find in script"],
  null,
  { title: "Insert command", items: [] },
  { title: "Insert instruction", items: [] },
  { title: "Insert Lua", items: [] },
];

/** The texts that are not of a script, and how they are called. */
const OTHERS = [
  { id: "tableLua", name: "Table's Lua", about: "Runs when the table is opened" },
  { id: "comments", name: "Table's notes", about: "What the table says about itself" },
] as const;
type Other = (typeof OTHERS)[number]["id"];
type Key = number | Other;
type Row = { key: Key; script?: GroupRow };

const textOf = (key: Key): TextOf =>
  typeof key === "number" ? { text: "script", id: key } : { text: key };

/** The scripts of the table, the text of one, and a console for Lua. */
export function ScriptsPage({ status, act }: { status: Status; act: Act }) {
  const scripts = status.groups.filter((g) => g.script);
  const rows: Row[] = [
    ...scripts.map((script) => ({ key: script.id, script })),
    ...OTHERS.map(({ id }) => ({ key: id })),
  ];
  const [picked, setPicked] = useState<Key | null>(null);
  const chosen = rows.find((r) => r.key === picked) ?? rows[0];
  const key = chosen?.key ?? "tableLua";
  const script = chosen?.script;
  const editor = useRef<EditorHandle>(null);

  const kept = useAnswer("script-text", { type: "text", of: textOf(key) });
  /** What is typed and not yet kept, by what it is the text of. */
  const [drafts, setDrafts] = useState<ReadonlyMap<Key, string>>(new Map());
  const latest = useRef(drafts);
  latest.current = drafts;
  const text = drafts.get(key) ?? (kept.fresh ? (kept.data ?? "") : "");

  const write = (key: Key, text: string) =>
    setDrafts((all) => {
      const next = new Map(all).set(key, text);
      latest.current = next;
      return next;
    });
  const keep = async () => {
    for (const [key, to] of latest.current) {
      await ask({ type: "script", do: "setText", of: textOf(key), to });
      // Unless it was typed on in the meantime.
      setDrafts((all) => {
        if (all.get(key) !== to) return all;
        const next = new Map(all);
        next.delete(key);
        latest.current = next;
        return next;
      });
    }
  };
  const keepIt = () => latest.current.size > 0 && act(keep());
  setKeeper(keep);

  const check = useAnswer("script-check", { type: "scriptCheck" });
  const checked = check.data?.text === text ? check.data : null;
  const startCheck = () => {
    if (key === "comments") return;
    const id = typeof key === "number" ? key : null;
    act(ask({ type: "script", do: "check", text, id }));
  };
  const { data: study } = useAnswer("study", { type: "study" });
  const [studied, setStudied] = useState(false);
  useGoals((goal) => {
    if (goal.page !== "scripts") return;
    setStudied(goal.id === null);
    if (goal.id !== null) setPicked(goal.id);
  });

  const add = async () => {
    let id: number | null = null;
    const adding = async () => {
      const of = { description: "New script", text: START, parent: null, before: null };
      id = await ask({ type: "addScript", ...of });
    };
    if ((await act(adding())) && id !== null) {
      setPicked(id);
      setRenaming(true);
    }
  };
  const turn = (of: GroupRow) =>
    act(
      of.turning === null
        ? keep().then(() => ask({ type: "setFrozen", id: of.id, frozen: of.state !== "on" }))
        : ask({ type: "script", do: "cancelTurning", id: of.id }),
    );
  const remove = () => script && act(ask({ type: "removeEntries", ids: [script.id] }));
  const [renaming, setRenaming] = useState(false);
  const rename = (to: string) => {
    setRenaming(false);
    if (script) act(ask({ type: "editGroup", id: script.id, edit: { field: "description", to } }));
  };

  const [finding, setFinding] = useState(false);
  const [what, setWhat] = useState("");
  const [by, setBy] = useState("");
  const [note, setNote] = useState("");
  const find = (back: boolean) =>
    setNote(editor.current?.find(what, back) === false && what ? "Not found" : "");
  const name = script?.description ?? OTHERS.find((o) => o.id === key)?.name ?? "";

  useCommands(
    "scripts",
    [
      { name: "New script", run: add },
      {
        name: "Turn script on or off",
        disabled: !script,
        keys: "Ctrl+Enter",
        run: () => script && turn(script),
      },
      { name: "Check script", keys: "Ctrl+Shift+C", disabled: key === "comments", run: startCheck },
      { name: "Rename script", disabled: !script, run: () => setRenaming(true) },
      { name: "Remove script", listKeys: "Delete", disabled: !script, run: remove },
      {
        name: "Stop timers of script",
        disabled: !script?.timer,
        run: () => script && act(ask({ type: "script", do: "stopTimers", id: script.id })),
      },
      { name: "Comment script lines", listKeys: "Ctrl+/", run: () => editor.current?.comment() },
      { name: "Find in script", listKeys: "Ctrl+F", run: () => setFinding(true) },
      ...HELP.flatMap(({ title, items }) =>
        items.map(({ code, about }) => ({
          name: `${title}: ${about}`,
          run: () => editor.current?.insert(code),
        })),
      ),
    ],
    "scripts",
  );
  const onKey = (event: KeyboardEvent) => {
    const does = { "/": () => editor.current?.comment(), f: () => setFinding(true) }[event.key];
    if (!event.ctrlKey || !does) return;
    event.preventDefault();
    does();
  };
  const menu = EDIT_MENU.map((item) => {
    if (!item || typeof item !== "object" || !("items" in item)) return item;
    const names = namesStarting(`${item.title}: `);
    const items: Items = names.map((n) => [n.slice(item.title.length + 2), n]);
    return { ...item, items };
  });

  return (
    <Panes
      name="scripts"
      page="scripts"
      labels={["scripts", "console"]}
      left={
        <>
          <Head title="Scripts">
            <button type="button" onClick={add}>
              New
            </button>
          </Head>
          <List
            label="Scripts"
            count={rows.length}
            at={(row) => rows[row]}
            keyOf={(row) => row.key}
            isPicked={(row) => row.key === key && !studied}
            onPick={(row) => {
              setStudied(false);
              setRenaming(false);
              setPicked(row.key);
            }}
            onOpen={(row) => (row.script ? turn(row.script) : editor.current?.focus())}
            onKey={(event) => {
              if (event.key === "Delete") remove();
              else if (event.key === " " && script) turn(script);
              else if (event.key === "F2") setRenaming(true);
              else return false;
              return true;
            }}
            onMenu={(event, row, element) =>
              openContextMenu(
                event,
                row?.script
                  ? [
                      [row.script.state === "on" ? "Turn off" : "Turn on", "Turn script on or off"],
                      ["Stop its timers", "Stop timers of script"],
                      ["Check for mistakes", "Check script"],
                      null,
                      ["Rename", "Rename script"],
                      ["Remove", "Remove script"],
                      null,
                      "New script",
                    ]
                  : ["New script"],
                element,
              )
            }
            style={{ "--columns": "26px minmax(0, 1fr)" } as React.CSSProperties}
          >
            {({ key: of, script }) =>
              script ? (
                <>
                  <input
                    type="checkbox"
                    className="toggle"
                    aria-label={`Turn ${script.description} on or off`}
                    checked={script.state === "on"}
                    onChange={() => turn(script)}
                  />
                  <span>
                    {script.description || "Without a name"}
                    {drafts.has(of) && " •"}
                    {script.turning !== null && (
                      <small> {Math.round(script.turning * 100)}%, double-click to stop</small>
                    )}
                    {script.timer !== null && <small> timer runs</small>}
                  </span>
                </>
              ) : (
                <>
                  <span />
                  <span className="dim" title={OTHERS.find((o) => o.id === of)?.about}>
                    {OTHERS.find((o) => o.id === of)?.name}
                    {drafts.has(of) && " •"}
                  </span>
                </>
              )
            }
          </List>
        </>
      }
      middle={
        studied && study ? (
          <Written
            key={study.address}
            study={study}
            act={act}
            onDone={(id) => {
              setStudied(false);
              if (id !== null) setPicked(id);
            }}
          />
        ) : (
          <>
            <div className="pane-head">
              {renaming && script ? (
                <input
                  aria-label="Name of the script"
                  // biome-ignore lint/a11y/noAutofocus: the user just chose to type here
                  autoFocus
                  defaultValue={script.description}
                  onFocus={(e) => e.target.select()}
                  onBlur={() => setRenaming(false)}
                  onKeyDown={(e) => {
                    onEnter(e, () => rename(e.currentTarget.value));
                    if (e.key === "Escape") setRenaming(false);
                  }}
                />
              ) : (
                <h2>{name}</h2>
              )}
              <span className="gap" />
              {checked?.good && <small className="good">{checked.good}</small>}
              {checked?.progress != null && (
                <button
                  type="button"
                  onClick={() => act(ask({ type: "script", do: "cancelCheck" }))}
                >
                  Checking {Math.round(checked.progress * 100)}%: stop
                </button>
              )}
              {key !== "comments" && (
                <button type="button" title="Ctrl+Shift+C" onClick={startCheck}>
                  Check
                </button>
              )}
              {script && (
                <button
                  type="button"
                  className={script.state === "on" ? undefined : "primary"}
                  title="Ctrl+Enter"
                  onClick={() => turn(script)}
                >
                  {script.turning !== null
                    ? "Stop"
                    : script.state === "on"
                      ? "Turn off"
                      : "Turn on"}
                </button>
              )}
            </div>
            {checked?.problem && (
              <button
                type="button"
                className="link message mistake"
                onClick={() => checked.line && editor.current?.goTo(checked.line)}
              >
                {checked.line && `Line ${checked.line}: `}
                {checked.problem}
              </button>
            )}
            <Problem text={kept.problem} />
            {finding && (
              // biome-ignore lint/a11y/noStaticElementInteractions: Escape closes it
              <div
                className="bar"
                onKeyDown={(e) => {
                  if (e.key !== "Escape") return;
                  setFinding(false);
                  editor.current?.focus();
                }}
              >
                <input
                  aria-label="Find"
                  placeholder="Find"
                  // biome-ignore lint/a11y/noAutofocus: the user just asked for it
                  autoFocus
                  spellCheck={false}
                  value={what}
                  onChange={(e) => setWhat(e.target.value)}
                  onKeyDown={(e) => onEnter(e, () => find(e.shiftKey))}
                />
                <button type="button" title="Shift+Enter" onClick={() => find(true)}>
                  Previous
                </button>
                <button type="button" title="Enter" onClick={() => find(false)}>
                  Next
                </button>
                <input
                  aria-label="Replace with"
                  placeholder="Replace with"
                  spellCheck={false}
                  value={by}
                  onChange={(e) => setBy(e.target.value)}
                />
                <button
                  type="button"
                  onClick={() => {
                    editor.current?.replace(what, by);
                    find(false);
                  }}
                >
                  Replace
                </button>
                <button
                  type="button"
                  onClick={() => setNote(`${editor.current?.replaceAll(what, by) ?? 0} replaced`)}
                >
                  All
                </button>
                <button type="button" onClick={() => setFinding(false)}>
                  Close
                </button>
                {note && <small>{note}</small>}
              </div>
            )}
            <Editor
              key={key}
              handle={editor}
              label={`Text of ${name}`}
              text={text}
              lua={key === "tableLua"}
              plain={key === "comments"}
              mistake={checked?.line ?? null}
              onChange={(text) => write(key, text)}
              onLeave={keepIt}
              onKey={onKey}
              onMenu={(event) => openContextMenu(event, menu)}
            />
          </>
        )
      }
      right={<Console act={act} />}
    />
  );
}
