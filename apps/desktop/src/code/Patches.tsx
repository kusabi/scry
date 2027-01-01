import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import type { PatchRow } from "../protocol";
import { spaced } from "./patching";

/** The changes to the code, each to take back. */
export function Patches(props: { patches: PatchRow[]; act: Act; onShow: (to: string) => void }) {
  const { patches, act, onShow } = props;
  const restore = (id: number) => act(ask({ type: "restore", id }));
  // The latest first, as one may cover another.
  const all = async () => {
    for (const { id } of [...patches].reverse()) if (!(await restore(id))) return;
  };
  useCommands(
    "patches",
    [{ name: "Restore all changed code", disabled: patches.length === 0, run: all }],
    "code",
  );
  if (patches.length === 0) return null;
  return (
    <div className="patches">
      <div className="bar">
        <h2>Changed code</h2>
        <small>Scry asks about these before it detaches.</small>
      </div>
      <div className="scroll">
        {patches.map((patch) => (
          <div
            className="patch"
            key={patch.id}
            title={`${spaced(patch.original)} → ${spaced(patch.bytes)}`}
          >
            <button type="button" className="link mono" onClick={() => onShow(patch.address)}>
              {patch.address}
            </button>
            <span className="mono">
              <span className="dim">{patch.before}</span> → {patch.after}
            </span>
            <button type="button" onClick={() => restore(patch.id)}>
              Restore
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
