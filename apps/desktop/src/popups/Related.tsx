import { useState } from "react";
import { closeWindow } from "../engine";
import { openTable } from "../tableFiles";

/** After attaching: offers to open one of the tables about the program. */
export function Related({ program, tables }: { program: string; tables: string[] }) {
  const [selected, setSelected] = useState(0);
  const [message, setMessage] = useState("");

  const open = async (path: string) => {
    try {
      await openTable(path);
      await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };

  return (
    <form
      className="popup"
      onSubmit={(event) => {
        event.preventDefault();
        const path = tables[selected];
        if (path) open(path);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") closeWindow();
        const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
        if (!step) return;
        event.preventDefault();
        const next = Math.min(Math.max(selected + step, 0), tables.length - 1);
        setSelected(next);
        const row = event.currentTarget.querySelectorAll<HTMLElement>(".related > button")[next];
        row?.focus();
      }}
    >
      <span>Open a table for {program}?</span>
      <div className="scroll related">
        {tables.map((path, i) => {
          const cut = path.lastIndexOf("\\");
          return (
            <button
              type="button"
              key={path}
              title={path}
              // biome-ignore lint/a11y/noAutofocus: the keys choose from here
              autoFocus={i === 0}
              className={i === selected ? "selected" : ""}
              onClick={() => setSelected(i)}
              onFocus={() => setSelected(i)}
              onDoubleClick={() => open(path)}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                open(path);
              }}
            >
              <span>{path.slice(cut + 1)}</span>
              <span className="dim">{path.slice(0, cut)}</span>
            </button>
          );
        })}
      </div>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      <div className="buttons">
        <button type="submit" className="primary">
          Open
        </button>
        <button type="button" onClick={closeWindow}>
          No
        </button>
      </div>
    </form>
  );
}
