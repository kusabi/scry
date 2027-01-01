import { useEffect, useState } from "react";
import { useCommands } from "../commands";
import { Registers } from "../debug/Registers";
import { type Act, ask, useAnswer } from "../engine";
import { Field, Head, onEnter, Problem, Switch } from "../Field";
import { goTo, useGoals } from "../go";
import { List, type Sight } from "../List";
import { Panes } from "../main/Panes";
import { openContextMenu } from "../openContextMenu";
import type { RegistersView, TraceWish } from "../protocol";

const USUAL: TraceWish = {
  from: "",
  most: "10000",
  seconds: "10",
  intoCalls: true,
  intoWindows: false,
  stays: false,
  startIf: "",
  untilIf: "",
  until: "",
};
const showCode = (address: string) => goTo({ page: "code", address });

/** What a thread of the program did from a line of code on, line by line. */
export function TracePage({ attached, act }: { attached: boolean; act: Act }) {
  const [wish, setWish] = useState(USUAL);
  const [place, setPlace] = useState("");
  const set = (change: Partial<TraceWish>) => setWish((was) => ({ ...was, ...change }));
  useGoals((goal) => {
    if (goal.page !== "trace") return;
    set({ from: goal.from });
    setPlace(goal.place);
  });
  const [sight, setSight] = useState<Sight>({ from: 0, count: 0 });
  const [open, setOpen] = useState(false);
  /** Calls that are not as the others: open, or closed. */
  const [turned, setTurned] = useState<number[]>([]);
  const { data: view } = useAnswer("trace", { type: "traceRows", rows: sight, open, turned }, 200);
  const [picked, setPicked] = useState<number | null>(null);
  const [registers, setRegisters] = useState<RegistersView | null>(null);
  const [message, setMessage] = useState("");
  const [looked, setLooked] = useState("");
  const [found, setFound] = useState<number[] | null>(null);
  const [reveal, setReveal] = useState<number | null>(null);
  const id = view?.id;
  useEffect(() => {
    setPicked(null);
    setTurned([]);
    setFound(null);
  }, [id]);
  useEffect(() => {
    setRegisters(null);
    if (picked === null) return;
    let old = false;
    ask({ type: "traceRegisters", line: picked }).then(
      (view) => {
        if (old) return;
        setRegisters(view);
        setMessage("");
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [picked, id]);

  const at = (row: number) => view?.rows[row - sight.from];
  const line = view?.rows.find((r) => r.line === picked);
  const turn = (line: number) =>
    setTurned((was) => (was.includes(line) ? was.filter((l) => l !== line) : [...was, line]));
  const start = async () => {
    let from = wish.from;
    const starting = async () => {
      from = await ask({ type: "resolve", address: from });
      await ask({ type: "trace", do: "start", wish: { ...wish, from } });
    };
    await act(starting());
  };
  const stop = () => act(ask({ type: "trace", do: "stop" }));
  const find = async (back: boolean) => {
    try {
      const lines = found ?? (await ask({ type: "findInTrace", text: looked }));
      setFound(lines);
      const now = picked ?? -1;
      const next = back ? lines.findLast((l) => l < now) : lines.find((l) => l > now);
      const to = next ?? (back ? lines.at(-1) : lines[0]);
      setMessage(lines.length ? "" : "No line has that.");
      if (to === undefined) return;
      // All calls open: then a line stands in the row of its number.
      setOpen(true);
      setTurned([]);
      setPicked(to);
      setReveal(to);
    } catch (error) {
      setMessage(String(error));
    }
  };
  useCommands(
    "trace",
    [
      { name: "Start trace", disabled: !attached || !wish.from || !!view?.running, run: start },
      { name: "Stop trace", disabled: !view?.running, run: stop },
      {
        name: "Open or close call",
        listKeys: "Enter",
        disabled: !line?.call,
        run: () => line && turn(line.line),
      },
      {
        name: "Open all calls",
        run: () => {
          setOpen(true);
          setTurned([]);
        },
      },
      {
        name: "Close all calls",
        run: () => {
          setOpen(false);
          setTurned([]);
        },
      },
      {
        name: "Show code of traced line",
        disabled: !line,
        run: () => line && showCode(line.address),
      },
      {
        name: "Show memory of traced line",
        disabled: !line?.usedAt,
        run: () => line?.usedAt && goTo({ page: "memory", address: line.usedAt }),
      },
      {
        name: "Copy traced line",
        disabled: !line,
        run: () =>
          line &&
          act(navigator.clipboard.writeText(`${line.place}  ${line.text}  ${line.used ?? ""}`)),
      },
    ],
    "trace",
  );
  return (
    <Panes
      name="trace"
      page="trace"
      labels={["what to trace", "registers"]}
      left={
        <>
          <Head title="Trace" />
          <div className="fields">
            <Field
              label="From"
              mono
              hint="Right-click a line of code"
              title={place}
              value={wish.from}
              onChange={(from) => set({ from })}
              onEnter={start}
            />
            <div className="control">
              <Field label="Most lines" value={wish.most} onChange={(most) => set({ most })} />
              <Field
                label="Most seconds"
                value={wish.seconds}
                onChange={(seconds) => set({ seconds })}
              />
            </div>
            <Switch
              label="Also what is called"
              on={wish.intoCalls}
              onChange={(intoCalls) => set({ intoCalls })}
            />
            <Switch
              label="Also code of Windows"
              on={wish.intoWindows}
              disabled={!wish.intoCalls}
              onChange={(intoWindows) => set({ intoWindows })}
            />
            <Switch
              label="Only the module it starts in"
              on={wish.stays}
              onChange={(stays) => set({ stays })}
            />
            <Field
              label="Start only if"
              hint="rcx = 1234"
              mono
              value={wish.startIf}
              onChange={(startIf) => set({ startIf })}
            />
            <Field
              label="End when"
              hint="eax > 100"
              mono
              value={wish.untilIf}
              onChange={(untilIf) => set({ untilIf })}
            />
            <Field
              label="End at address"
              mono
              value={wish.until}
              onChange={(until) => set({ until })}
            />
          </div>
          <div className="actions control">
            {view?.running ? (
              <button type="button" className="grow" onClick={stop}>
                Stop
              </button>
            ) : (
              <button
                type="button"
                className="primary grow"
                disabled={!attached || !wish.from}
                onClick={start}
              >
                Start
              </button>
            )}
          </div>
        </>
      }
      middle={
        <>
          <Head title={view?.state || "Trace"}>
            {id != null && <small>{view?.total.toLocaleString()} lines</small>}
          </Head>
          <div className="bar">
            <input
              className="mono"
              aria-label="Find in trace"
              placeholder="Find a value, an address or a condition"
              spellCheck={false}
              value={looked}
              onChange={(e) => {
                setLooked(e.target.value);
                setFound(null);
              }}
              onKeyDown={(e) => onEnter(e, () => find(e.shiftKey))}
            />
            {found && <small>{found.length.toLocaleString()} found</small>}
            <button type="button" disabled={!id || !looked} onClick={() => find(true)}>
              Previous
            </button>
            <button type="button" disabled={!id || !looked} onClick={() => find(false)}>
              Next
            </button>
          </div>
          <Problem text={message} />
          <List
            label="Lines of the trace"
            count={view?.count ?? 0}
            at={at}
            keyOf={(row) => row.line}
            isPicked={(row) => row.line === picked}
            onPick={(row) => setPicked(row.line)}
            onOpen={(row) => (row.call ? turn(row.line) : showCode(row.address))}
            onSight={setSight}
            reveal={reveal}
            onKey={(event) => {
              const opens = { ArrowRight: false, ArrowLeft: true }[event.key];
              if (opens === undefined || !line?.call || line.open !== opens) return false;
              turn(line.line);
              return true;
            }}
            onMenu={(event, row, element) =>
              row &&
              openContextMenu(
                event,
                [
                  [row.open ? "Close call" : "Open call", "Open or close call"],
                  "Open all calls",
                  "Close all calls",
                  null,
                  ["Show code", "Show code of traced line"],
                  ["Show in memory", "Show memory of traced line"],
                  ["Copy", "Copy traced line"],
                ],
                element,
              )
            }
            style={
              {
                "--columns": "minmax(90px, 200px) minmax(180px, 1.2fr) minmax(0, 1fr)",
              } as React.CSSProperties
            }
            empty={
              view?.running
                ? "Nothing yet. Make the program run this line."
                : "It records what the program does from a line of code on. Right-click a line under Code and choose Trace from here."
            }
          >
            {(row) => (
              <>
                <span className="mono dim" title={row.address}>
                  {row.place}
                </span>
                <span className="op mono" style={{ paddingLeft: 10 + row.depth * 14 }}>
                  {row.call ? (
                    <button
                      type="button"
                      className="fold"
                      tabIndex={-1}
                      aria-label={row.open ? "Close call" : "Open call"}
                      aria-expanded={row.open}
                      onClick={() => turn(row.line)}
                    >
                      {row.open ? "▾" : "▸"}
                    </button>
                  ) : (
                    <span className="fold" />
                  )}
                  {row.tokens.map((token, i) => (
                    <span key={i} className={token.kind}>
                      {token.name ?? token.text}
                    </span>
                  ))}
                </span>
                <span className="mono" title={row.used ?? undefined}>
                  {row.used}
                </span>
              </>
            )}
          </List>
        </>
      }
      right={
        registers ? (
          <Registers view={registers} onShowCode={showCode} />
        ) : (
          <>
            <Head title="Registers" />
            <p className="empty">Choose a line: what the registers held before it shows here.</p>
          </>
        )
      }
    />
  );
}
