import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, useAnswer } from "../engine";
import { Head } from "../Field";
import { openContextMenu } from "../openContextMenu";

/** Lua that runs at once, and what it says. */
export function Console({ act }: { act: Act }) {
  const { data } = useAnswer("console", { type: "console" }, 200);
  const [code, setCode] = useState("");
  /** What was typed before, and which of it the arrows are at. */
  const typed = useRef<string[]>([]);
  const at = useRef(0);
  const end = useRef<HTMLDivElement>(null);
  const lines = data?.lines ?? [];
  useEffect(() => {
    // Not as the result of the effect: it is a promise in a new WebView.
    end.current?.scrollIntoView({ block: "nearest" });
  }, [lines.length]);

  const run = async () => {
    if (!code.trim()) return;
    typed.current = [...typed.current.filter((c) => c !== code), code];
    at.current = typed.current.length;
    if (await act(ask({ type: "script", do: "runLua", code }))) setCode("");
  };
  const stop = () => act(ask({ type: "script", do: "stopLua" }));
  const clear = () => act(ask({ type: "script", do: "clearConsole" }));
  const copy = () => act(navigator.clipboard.writeText(lines.map((l) => l.text).join("\n")));
  useCommands(
    "console",
    [
      { name: "Stop Lua", disabled: !data?.running, run: stop },
      { name: "Clear Lua console", disabled: lines.length === 0, run: clear },
      { name: "Copy Lua console", disabled: lines.length === 0, run: copy },
    ],
    "scripts",
  );
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      run();
    } else if (step && !code.includes("\n")) {
      event.preventDefault();
      at.current = Math.max(0, Math.min(at.current + step, typed.current.length));
      setCode(typed.current[at.current] ?? "");
    }
  };
  return (
    <>
      <Head title="Lua console">
        {data?.running && (
          <button type="button" onClick={stop}>
            Stop
          </button>
        )}
      </Head>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: the menu is also in the palette */}
      <div
        className="fill console"
        onContextMenu={(event) =>
          openContextMenu(event, [
            ["Copy all", "Copy Lua console"],
            ["Clear", "Clear Lua console"],
            ["Stop", "Stop Lua"],
          ])
        }
      >
        {lines.length === 0 && (
          <p className="empty">Type Lua below: it runs at once, and its answer shows here.</p>
        )}
        {lines.map((line, i) => (
          <pre key={i} className={line.kind}>
            {line.kind === "typed" ? `> ${line.text}` : line.text}
          </pre>
        ))}
        <div ref={end} />
      </div>
      <div className="actions">
        <textarea
          className="mono"
          aria-label="Lua to run"
          placeholder="return readInteger('game.exe+10')"
          rows={2}
          spellCheck={false}
          value={code}
          onChange={(e) => setCode(e.target.value)}
          onKeyDown={onKeyDown}
        />
      </div>
    </>
  );
}
