import { useEffect, useState } from "react";
import { keysOf, type Listed, listCommands } from "../commands";
import { closeWindow } from "../engine";
import { loadSettings, NONE, onSettings, saveSettings, settings } from "../settings";

/** The keys a command has now: those the user chose, or those it came with. */
const keysNow = (command: Listed) => {
  const chosen = settings().keys[command.name];
  return chosen === undefined ? command.defaultKeys : chosen === NONE ? undefined : chosen;
};

export function Settings() {
  const [commands, setCommands] = useState<Listed[]>([]);
  const [filter, setFilter] = useState("");
  /** The command that waits for keys to be pressed. */
  const [recording, setRecording] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [failed, setFailed] = useState("");
  const [, setVersion] = useState(0);

  useEffect(() => {
    loadSettings().then(setProblem, (error) => setProblem(String(error)));
    return onSettings(() => setVersion((v) => v + 1));
  }, []);
  useEffect(() => listCommands(setCommands), []);

  const change = async (name: string, keys: string | undefined) => {
    const next = { ...settings().keys };
    // Back to what it came with: nothing to keep.
    if (keys === undefined) delete next[name];
    else next[name] = keys;
    try {
      await saveSettings({ ...settings(), keys: next });
      setFailed("");
    } catch (error) {
      setFailed(String(error));
    }
  };

  useEffect(() => {
    if (recording === null) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") return setRecording(null);
      const keys = keysOf(event);
      if (!keys) return;
      setRecording(null);
      change(recording, keys);
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording]);

  const words = filter.toLowerCase().split(/\s+/);
  const shown = commands.filter((c) => words.every((w) => c.name.toLowerCase().includes(w)));
  const takenBy = (command: Listed) => {
    const keys = keysNow(command);
    if (!keys) return undefined;
    return commands.find((c) => c.name !== command.name && keysNow(c) === keys)?.name;
  };

  return (
    <div className="popup">
      {problem && (
        <span className="message" role="alert">
          {problem}
        </span>
      )}
      {failed && (
        <span className="message" role="alert">
          {failed}
        </span>
      )}
      <h2>Shortcuts</h2>
      <input
        aria-label="Filter commands"
        placeholder="Find a command"
        autoComplete="off"
        spellCheck={false}
        value={filter}
        onChange={(e) => setFilter(e.target.value)}
      />
      <div className="scroll settings-keys">
        {shown.map((c) => {
          const keys = keysNow(c);
          const other = takenBy(c);
          const changed = settings().keys[c.name] !== undefined;
          return (
            <div key={c.name} className="setting">
              <span>{c.name}</span>
              <span className="taken">{other && `Also used by ${other}`}</span>
              <button
                type="button"
                aria-label={`Keys of ${c.name}`}
                className={recording === c.name ? "selected" : undefined}
                onClick={() => setRecording(c.name)}
              >
                {recording === c.name ? "Press keys…" : (keys ?? "none")}
              </button>
              <button
                type="button"
                disabled={keys === undefined}
                onClick={() => change(c.name, NONE)}
              >
                None
              </button>
              <button type="button" disabled={!changed} onClick={() => change(c.name, undefined)}>
                Reset
              </button>
            </div>
          );
        })}
      </div>
      <div className="buttons">
        <button type="button" className="primary" onClick={closeWindow}>
          Close
        </button>
      </div>
    </div>
  );
}
