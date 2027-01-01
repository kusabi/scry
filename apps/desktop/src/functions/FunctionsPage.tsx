import { useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, useAnswer } from "../engine";
import { Field, Head, Problem } from "../Field";
import { goTo, useGoals } from "../go";
import { List } from "../List";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { ConnectionRow } from "../protocol";

/** Functions that the table names, what they call and what calls them. */
export function FunctionsPage({ attached, act }: { attached: boolean; act: Act }) {
  const { data } = useAnswer("functions", { type: "functions" }, 500);
  const [filter, setFilter] = useState("");
  const [type, setType] = useState("");
  /** Where the user has been. The last one is shown. */
  const [visited, setVisited] = useState<string[]>([]);
  /** One whose place is not there now, or has no name. */
  const [pickedId, setPickedId] = useState<number | null>(null);
  const [picked, setPicked] = useState<ConnectionRow | null>(null);
  const address = visited.at(-1);
  const all = data ?? [];
  const types = [...new Set(all.flatMap((f) => f.types))].sort();
  const words = filter.toLowerCase().split(/\s+/);
  const shown = all.filter((f) => {
    const text = `${f.signature} ${f.note}`.toLowerCase();
    return (!type || f.types.includes(type)) && words.every((w) => text.includes(w));
  });
  const chosen = all.find((f) => (address ? f.address === address : f.id === pickedId));

  const visit = (to: string) => {
    setPicked(null);
    setVisited((was) => (was.at(-1) === to ? was : [...was, to]));
  };
  useGoals((goal) => goal.page === "functions" && visit(goal.address));
  const { data: view, problem } = useAnswer(
    "connections",
    attached && address ? { type: "connections", address } : null,
  );
  const openCode = (at: string | null | undefined) => at && goTo({ page: "code", address: at });
  const back = () => setVisited((was) => (was.length > 1 ? was.slice(0, -1) : was));
  const clear = () =>
    chosen?.address &&
    act(ask({ type: "setComment", address: chosen.address, comment: null, header: "" }));
  useCommands(
    "functions",
    [
      { name: "Show code of function", disabled: !address, run: () => openCode(address) },
      { name: "Go back to last function", disabled: visited.length < 2, run: back },
      { name: "Remove name of function", disabled: !chosen?.address, run: clear },
      {
        name: "Show connection",
        listKeys: "Enter",
        disabled: !picked,
        run: () => picked && visit(picked.address),
      },
      { name: "Show code of connection", disabled: !picked, run: () => openCode(picked?.address) },
      {
        name: "Show line that calls",
        disabled: !picked?.lines.length,
        run: () => openCode(picked?.lines[0]),
      },
    ],
    "functions",
  );
  const connections = (title: string, about: string, rows: ConnectionRow[] | undefined) => (
    <div className="column" key={title}>
      <Head title={title}>
        <small>{rows?.length.toLocaleString()}</small>
      </Head>
      <List
        label={title}
        count={rows?.length ?? 0}
        at={(row) => rows?.[row]}
        keyOf={(row, i) => `${row.address}/${i}`}
        isPicked={(row) => row === picked}
        onPick={setPicked}
        onOpen={(row) => visit(row.address)}
        onMenu={(event, row, element) =>
          row &&
          openContextMenu(
            event,
            [
              ["Show what it is connected to", "Show connection"],
              ["Show code", "Show code of connection"],
              ["Show the line", "Show line that calls"],
            ],
            element,
          )
        }
        style={{ "--columns": "minmax(0, 1fr) 4em" } as React.CSSProperties}
        empty={address ? about : ""}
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
      labels={["functions", "the name"]}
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
            at={(row) => shown[row]}
            keyOf={(f) => f.id}
            isPicked={(f) => f === chosen}
            onPick={(f) => {
              setPickedId(f.id);
              if (f.address) visit(f.address);
              else setVisited([]);
            }}
            onOpen={(f) => openCode(f.address)}
            onMenu={(event, f, element) =>
              f &&
              openContextMenu(
                event,
                [
                  ["Show code", "Show code of function"],
                  null,
                  ["Remove its name", "Remove name of function"],
                ],
                element,
              )
            }
            empty={
              all.length === 0
                ? "Functions you name show here. Right-click a line of code and choose Comment: the text above the line is the name of its function."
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
        <>
          <Head
            title={
              address ? <span className="mono">{chosen?.signature ?? address}</span> : "Connections"
            }
          >
            {visited.length > 1 && (
              <button type="button" onClick={back}>
                Back
              </button>
            )}
            <button type="button" disabled={!address} onClick={() => openCode(address)}>
              Show code
            </button>
          </Head>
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
          <div className="code-stop columns">
            {connections("Called by", "Nothing calls it directly.", view?.callers)}
            {connections("Calls", "It calls nothing.", view?.calls)}
            {(view?.takers.length ?? 0) > 0 && connections("Address taken by", "", view?.takers)}
          </div>
        </>
      }
      right={<Name key={`${address}/${chosen?.id}`} address={address} of={chosen} act={act} />}
    />
  );
}

/** What the function is called, and notes about it. */
function Name(props: {
  address: string | undefined;
  of: { signature: string; note: string; place: string } | undefined;
  act: Act;
}) {
  const { address, of, act } = props;
  const [signature, setSignature] = useState(of?.signature ?? "");
  const [note, setNote] = useState(of?.note ?? "");
  const same = signature === (of?.signature ?? "") && note === (of?.note ?? "");
  const save = () => {
    if (!address || same) return;
    const header = [signature.trim(), note.trim()].filter(Boolean).join("\n");
    act(ask({ type: "setComment", address, comment: null, header }));
  };
  return (
    <>
      <Head title="Name and notes" />
      <div className="fields">
        {address || of ? (
          <>
            <Field
              label="What it is called, takes and returns"
              hint="void Player::hit(int damage)"
              mono
              value={signature}
              onChange={setSignature}
              onEnter={save}
            />
            <label>
              Notes
              <textarea rows={8} value={note} onChange={(e) => setNote(e.target.value)} />
            </label>
            {of && <small className="mono">{of.place}</small>}
          </>
        ) : (
          <p className="empty">Choose a function.</p>
        )}
      </div>
      <div className="actions control">
        <button type="button" className="primary grow" disabled={!address || same} onClick={save}>
          Save
        </button>
      </div>
    </>
  );
}
