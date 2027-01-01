import { useState } from "react";
import { ask, closeWindow, type Then, useStatus } from "../engine";
import { finish } from "../leaving";

/** In a popup of its own: asks, and then does what the program is left for. */
export function Detach({ then }: { then: Then }) {
  const onLeft = async () => {
    // It has been left by now. With the main window gone, this one goes by itself.
    if (then !== "detach") await finish(then);
    if (then !== "exit") await closeWindow();
  };
  const verb = { detach: "detach", restart: "restart", exit: "close" }[then];
  return <Changed verb={verb} onLeft={onLeft} />;
}

/** Asks whether changed code is put back, detaches, and then calls `onLeft`. */
export function Changed(props: { verb: string; onLeft: () => Promise<unknown> }) {
  const { verb, onLeft } = props;
  const { status } = useStatus();
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const detach = async (keepPatches: boolean) => {
    setBusy(true);
    try {
      await ask({ type: "detach", keepPatches });
      await onLeft();
    } catch (error) {
      setMessage(String(error));
    }
    setBusy(false);
  };
  const patches = status?.patches ?? [];
  const scripts = status?.scriptsOn ?? [];
  return (
    <div className="popup">
      <span>
        You are about to detach from {status?.process?.name ?? "the program"}, but these cheats and
        code changes are still there. Would you like to reverse them?
      </span>
      <div className="scroll">
        {scripts.map((name, i) => (
          <div className="patch" key={`script-${i}`}>
            <span>{name}</span>
            <span className="dim">script, on</span>
          </div>
        ))}
        {patches.map((patch) => (
          <div className="patch" key={patch.id}>
            <span className="mono">{patch.address}</span>
            <span className="mono">
              <span className="dim">{patch.before}</span> → {patch.after}
            </span>
          </div>
        ))}
      </div>
      <small>
        Changes that you leave stay until the program ends. Scry cannot undo them later.
      </small>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      <div className="buttons">
        <button type="button" className="primary" disabled={busy} onClick={() => detach(false)}>
          Reverse and {verb}
        </button>
        <button type="button" disabled={busy} onClick={() => detach(true)}>
          Leave them and {verb}
        </button>
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </div>
  );
}
