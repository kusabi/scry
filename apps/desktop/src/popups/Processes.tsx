import { useState } from "react";
import { ask, closeWindow, useLook } from "../engine";
import { isChanged } from "../leaving";
import type { ProcessInfo } from "../protocol";
import { Changed } from "./Changed";
import { Related } from "./Related";

export function Processes() {
  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [filter, setFilter] = useState("");
  const [message, setMessage] = useState("");
  /** Tables to offer, once attached to a program that has some. */
  const [related, setRelated] = useState<{ program: string; tables: string[] }>();

  useLook("processes", { type: "processes" }, 1000, (got) => {
    if ("data" in got) setProcesses(got.data);
    else setMessage(got.error);
  });

  /** Chosen, while the user is asked about changes to the program before it. */
  const [next, setNext] = useState<ProcessInfo>();

  const choose = async (process: ProcessInfo) => {
    try {
      if (isChanged(await ask({ type: "status", rows: null }))) setNext(process);
      else await attach(process);
    } catch (error) {
      setMessage(String(error));
    }
  };
  const attach = async ({ pid, name }: ProcessInfo) => {
    setNext(undefined);
    try {
      await ask({ type: "attach", pid });
      const { offers } = (await ask({ type: "status", rows: null })).table;
      if (offers.length) setRelated({ program: name, tables: offers });
      else await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };

  const wanted = filter.trim().toLowerCase();
  const shown = processes
    .filter((p) => `${p.name}\n${p.window}\n${p.pid}`.toLowerCase().includes(wanted))
    // Those with a window first: they are the likely ones.
    .sort((a, b) => Number(!a.window) - Number(!b.window) || a.name.localeCompare(b.name));
  if (related) return <Related {...related} />;
  if (next) return <Changed verb="switch" onLeft={() => attach(next)} />;
  return (
    <form
      className="popup"
      onSubmit={(event) => {
        event.preventDefault();
        if (shown[0]) choose(shown[0]);
      }}
    >
      <input
        // biome-ignore lint/a11y/noAutofocus: the window is there to type in
        autoFocus
        placeholder="Name, window title or PID"
        autoComplete="off"
        spellCheck={false}
        value={filter}
        onChange={(e) => setFilter(e.target.value)}
      />
      <div className="scroll processes">
        {shown.map((p) => (
          <button type="button" key={p.pid} onClick={() => choose(p)}>
            <span>{p.name}</span>
            <span className="dim">{p.window}</span>
            <span className="dim">{p.pid}</span>
          </button>
        ))}
      </div>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
    </form>
  );
}
