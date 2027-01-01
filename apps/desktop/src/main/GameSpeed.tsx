import { useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import { onEnter, Segments } from "../Field";
import type { SpeedView } from "../protocol";

const SPEEDS = [
  [0.5, "0.5x", "Half as fast"],
  [1, "1x", "Back to normal"],
  [2, "2x", "Twice as fast"],
  [5, "5x", "Five times as fast"],
] as const;

const WARNING = "Not for online games. Some games ban for it, also offline.";

/** `1.5`, `1,5` or `1.5x`. Null if it is no number: the engine says which numbers it takes. */
function parse(text: string) {
  const number = text.trim().replace(/\s*x$/i, "").replace(",", ".");
  return number === "" || Number.isNaN(Number(number)) ? null : Number(number);
}

/** How fast the clock of the program goes. */
export function GameSpeed(props: { speed: SpeedView; running: boolean; act: Act }) {
  const { speed, running, act } = props;
  const [typed, setTyped] = useState("");
  const other = parse(typed);
  const set = (to: number) => act(ask({ type: "setSpeed", speed: to }));
  const setOther = async () => {
    if (running && other !== null && (await set(other))) setTyped("");
  };
  useCommands(
    "speed",
    SPEEDS.map(([to, name, about]) => ({
      name: `Game speed ${name}: ${about.toLowerCase()}`,
      disabled: !running,
      run: () => set(to),
    })),
  );
  return (
    <div className="game-speed">
      <div className="bar">
        <h2>Game speed</h2>
        <span className="gap" />
        {running && speed.speed !== 1 && <span className="speed">{speed.speed}x</span>}
      </div>
      <div className="fields">
        <Segments
          label="Game speed"
          options={SPEEDS}
          value={running ? speed.speed : null}
          onChange={set}
          disabled={!running}
        />
        <div className="control">
          <input
            aria-label="Another speed"
            placeholder="Another, such as 1.5"
            autoComplete="off"
            value={typed}
            disabled={!running}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => onEnter(e, setOther)}
          />
          <button type="button" disabled={!running || other === null} onClick={setOther}>
            Set
          </button>
        </div>
        <small title={WARNING}>
          {running && speed.speed !== 1 && !speed.noticed
            ? "The game has not asked for the time yet, so nothing has changed so far."
            : WARNING}
        </small>
      </div>
    </div>
  );
}
