import { useState } from "react";
import { Code } from "../code/Code";
import { tellNoted } from "../code/noted";
import { useCommands } from "../commands";
import { type Act, ask, openWindow, useAnswer } from "../engine";
import { Head, Problem } from "../Field";
import { goTo, useGoals } from "../go";
import { List } from "../List";
import type { Items } from "../Menu";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { ConnectionRow, Status } from "../protocol";

const FUNCTION_MENU: Items = [
  ["Edit properties…", "Edit properties of function…"],
  ["Remove its name", "Remove name of function"],
  null,
  ["Show on the Code page", "Show code of function"],
];

const CONNECTION_MENU: Items = [
  ["Go to it", "Show connection"],
  ["Go to the line that calls", "Show line that calls"],
  null,
  ["Edit properties…", "Edit properties of connection…"],
  ["Show on the Code page", "Show code of connection"],
];

/** Of a call through a pointer, or from code of no known function, only the line is known. */
const isFunction = (row: ConnectionRow) => !row.lines.includes(row.address);

/** Functions that the table names, their code, what they call and what calls them. */
export function FunctionsPage(props: { status: Status; shown: boolean; act: Act }) {
  const { status, shown: isShown, act } = props;
  const attached = !!status.process?.running;
  const { data } = useAnswer("functions", { type: "functions" }, 500);
  const [filter, setFilter] = useState("");
  const [type, setType] = useState("");
  /** Where the user has been in the code. The last one is shown. */
  const [visited, setVisited] = useState<string[]>([]);
  /** The function that the code says a place is in. */
  const [located, setLocated] = useState<{ at: string; start: string | undefined } | null>(null);
  /** One whose place is not there now. */
  const [pickedId, setPickedId] = useState<number | null>(null);
  const [picked, setPicked] = useState<{ list: string; row: ConnectionRow } | null>(null);
  const at = visited.at(-1);
  const all = data ?? [];
  const types = [...new Set(all.flatMap((f) => f.types))].sort();
  const words = filter.toLowerCase().split(/\s+/);
  const shown = all.filter((f) => {
    const text = `${f.signature} ${f.note}`.toLowerCase();
    return (!type || f.types.includes(type)) && words.every((w) => text.includes(w));
  });
  // A place with a name is a function, whatever the program says. None until the code is read.
  const address =
    at && !all.some((f) => f.address === at)
      ? located?.at === at
        ? (located.start ?? at)
        : undefined
      : at;
  const chosen = all.find((f) => (at ? f.address === address : f.id === pickedId));

  const visit = (to: string) => {
    setPicked(null);
    setVisited((was) => (was.at(-1) === to ? was : [...was, to]));
  };
  useGoals((goal) => goal.page === "functions" && visit(goal.address));
  const { data: view, problem } = useAnswer(
    "connections",
    attached && address ? { type: "connections", address } : null,
  );
  const openCode = (to: string | undefined) => to && goTo({ page: "code", address: to });
  const edit = (to: string | undefined) => to && act(openWindow({ type: "function", address: to }));
  const back = () => setVisited((was) => (was.length > 1 ? was.slice(0, -1) : was));
  const clear = async () => {
    if (!chosen?.address) return;
    const at = chosen.address;
    if (await act(ask({ type: "setComment", address: at, comment: null, header: "" }))) tellNoted();
  };
  const row = picked?.row;
  useCommands(
    "function-list",
    [
      {
        name: "Edit properties of function…",
        disabled: !attached || !address,
        run: () => edit(address),
      },
      { name: "Show code of function", disabled: !address, run: () => openCode(address) },
      { name: "Remove name of function", disabled: !attached || !chosen?.address, run: clear },
      {
        name: "Show connection",
        listKeys: "Enter",
        disabled: !row,
        run: () => row && visit(row.address),
      },
      {
        name: "Edit properties of connection…",
        disabled: !attached || !row || !isFunction(row),
        run: () => edit(row?.address),
      },
      { name: "Show code of connection", disabled: !row, run: () => openCode(row?.address) },
      {
        name: "Show line that calls",
        disabled: !row?.lines.length,
        run: () => row?.lines[0] && visit(row.lines[0]),
      },
    ],
    "functions",
  );
  const connections = (title: string, about: string, rows: ConnectionRow[] | undefined) => (
    <div className="column connections" key={title}>
      <Head title={title}>
        <small>{rows?.length.toLocaleString()}</small>
      </Head>
      <List
        label={title}
        count={rows?.length ?? 0}
        at={(n) => rows?.[n]}
        keyOf={(row, n) => `${row.address}/${n}`}
        isPicked={(row) => picked?.list === title && picked.row.address === row.address}
        onPick={(row) => setPicked({ list: title, row })}
        onOpen={(row) => visit(row.address)}
        onMenu={(event, row, element) => row && openContextMenu(event, CONNECTION_MENU, element)}
        style={{ "--columns": "minmax(0, 1fr) 4em" } as React.CSSProperties}
        empty={view ? about : ""}
      >
        {(row) => (
          <>
            <span title={row.place} className={row.function === null ? "mono dim" : undefined}>
              {row.name ?? row.place}
            </span>
            <small>{row.lines.length > 1 && `${row.lines.length}×`}</small>
          </>
        )}
      </List>
    </div>
  );
  return (
    <Panes
      name="functions"
      page="functions"
      labels={["functions", "calls"]}
      left={
        <>
          <Head title="Functions">
            <small>{shown.length.toLocaleString()}</small>
          </Head>
          <div className="bar">
            <input
              aria-label="Find a function"
              placeholder="Find a function"
              spellCheck={false}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
            {types.length > 0 && (
              <select aria-label="Of a type" value={type} onChange={(e) => setType(e.target.value)}>
                <option value="">All types</option>
                {types.map((t) => (
                  <option key={t}>{t}</option>
                ))}
              </select>
            )}
          </div>
          <List
            label="Functions"
            count={shown.length}
            at={(n) => shown[n]}
            keyOf={(f) => f.id}
            isPicked={(f) => f === chosen}
            onPick={(f) => {
              setPickedId(f.id);
              if (f.address) visit(f.address);
              else setVisited([]);
            }}
            onOpen={(f) => edit(f.address ?? undefined)}
            onMenu={(event, f, element) => f && openContextMenu(event, FUNCTION_MENU, element)}
            empty={
              all.length === 0
                ? "Functions you name show here. Right-click a line of code and choose Function properties."
                : "None has that in its name."
            }
          >
            {(f) => (
              <span
                title={`${f.signature}\n${f.note}\n${f.place}`}
                className={f.address ? "" : "dim"}
              >
                {f.name}
              </span>
            )}
          </List>
        </>
      }
      middle={
        <Code
          page="functions"
          offers={isShown}
          target={null}
          history={{ visited, setVisited }}
          onLocated={(at, start) => setLocated({ at, start })}
          empty={
            chosen ? "The place of this function is not in the program now." : "Choose a function."
          }
          status={status}
          act={act}
          onShowMemory={(address) => goTo({ page: "memory", address })}
          onWatch={() => goTo({ page: "breakpoints" })}
        />
      }
      right={
        <>
          {/* biome-ignore lint/a11y/noStaticElementInteractions: the list has the same menu for keys */}
          <div onContextMenu={(e) => address && openContextMenu(e, FUNCTION_MENU)}>
            <Head
              title={
                <span title={chosen?.signature}>{chosen?.name ?? address ?? "Connections"}</span>
              }
            >
              {visited.length > 1 && (
                <button type="button" onClick={back}>
                  Back
                </button>
              )}
            </Head>
            {chosen?.note && <p className="function-note">{chosen.note}</p>}
          </div>
          {view?.start && (
            <p className="notice">
              No function starts here.{" "}
              <button
                type="button"
                className="link"
                onClick={() => view.start && visit(view.start)}
              >
                Show the one it is in
              </button>
            </p>
          )}
          {view?.progress != null && (
            <div className="bar">
              <progress max={1} value={view.progress} />
              <small>Looking for what calls it</small>
            </div>
          )}
          <Problem text={problem} />
          {connections("Calls", "It calls nothing.", view?.calls)}
          {connections("Called by", "Nothing calls it directly.", view?.callers)}
          {(view?.takers.length ?? 0) > 0 && connections("Address taken by", "", view?.takers)}
        </>
      }
    />
  );
}
