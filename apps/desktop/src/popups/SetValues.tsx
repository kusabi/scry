import { type FormEvent, useState } from "react";
import { ask, closeWindow, useStatus } from "../engine";
import type { Failure } from "../protocol";

/** One value for several entries of the table. Those that could not be set stay listed. */
export function SetValues({ ids }: { ids: number[] }) {
  const { status } = useStatus();
  const [value, setValue] = useState("");
  const [message, setMessage] = useState("");
  const [failures, setFailures] = useState<Failure[]>([]);

  const name = (id: number) => {
    const entry = status?.entries.find((e) => e.id === id);
    if (entry) return `${entry.description || "No description"} (${entry.place})`;
    const group = status?.groups.find((g) => g.id === id);
    return group ? `Group ${group.description || "without description"}` : `Entry ${id}`;
  };
  const set = async (event: FormEvent) => {
    event.preventDefault();
    try {
      // Again, those that failed: the others have it.
      const todo = failures.length > 0 ? failures.map((f) => f.id) : ids;
      const failed = (await ask({ type: "setValues", ids: todo, value })) ?? [];
      setMessage("");
      setFailures(failed);
      if (failed.length === 0) await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };
  return (
    <form className="popup" onSubmit={set}>
      <label>
        New value for {ids.length} {ids.length === 1 ? "item" : "items"}
        <input
          // biome-ignore lint/a11y/noAutofocus: the window is there to type in
          autoFocus
          className="mono"
          autoComplete="off"
          spellCheck={false}
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
      </label>
      <span className="message" role="alert">
        {message}
      </span>
      {failures.length > 0 && (
        <div className="scroll">
          <p>Could not be set:</p>
          <ul>
            {failures.map((f) => (
              <li key={f.id}>
                {name(f.id)}: {f.reason}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="buttons">
        <button type="submit" className="primary">
          {failures.length > 0 ? "Try again" : "Set"}
        </button>
        <button type="button" onClick={closeWindow}>
          {failures.length > 0 ? "Close" : "Cancel"}
        </button>
      </div>
    </form>
  );
}
