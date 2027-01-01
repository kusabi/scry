import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { type Listed, listCommands, runCommand } from "../commands";
import { closeWindow } from "../engine";

/** The command palette. */
export function Commands() {
  const [commands, setCommands] = useState<Listed[]>([]);
  const [filter, setFilter] = useState("");
  const [current, setCurrent] = useState(0);
  const chosen = useRef<HTMLButtonElement>(null);

  useEffect(() => listCommands(setCommands), []);
  useEffect(() => {
    chosen.current?.scrollIntoView({ block: "nearest" });
  });

  const words = filter.toLowerCase().split(/\s+/);
  const shown = commands.filter((c) => words.every((w) => c.name.toLowerCase().includes(w)));
  const at = Math.min(current, shown.length - 1);
  const command = shown[at];

  const onKeyDown = (event: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && shown.length > 0) {
      event.preventDefault();
      setCurrent((at + step + shown.length) % shown.length);
    }
    if (event.key === "Escape") closeWindow();
  };
  return (
    <form
      className="popup"
      onSubmit={(event) => {
        event.preventDefault();
        if (command && !command.disabled) runCommand(command.name);
      }}
    >
      <input
        // biome-ignore lint/a11y/noAutofocus: the window is there to type in
        autoFocus
        aria-label="Command"
        placeholder="What do you want to do?"
        autoComplete="off"
        spellCheck={false}
        value={filter}
        onKeyDown={onKeyDown}
        onChange={(e) => {
          setFilter(e.target.value);
          setCurrent(0);
        }}
      />
      <div className="scroll commands">
        {shown.map((c) => (
          <button
            type="button"
            key={c.name}
            ref={c === command ? chosen : undefined}
            className={c === command ? "selected" : undefined}
            disabled={c.disabled}
            onClick={() => runCommand(c.name)}
          >
            <span>{c.name}</span>
            <kbd>{c.keys ?? c.listKeys}</kbd>
          </button>
        ))}
      </div>
    </form>
  );
}
