import { useState } from "react";
import { Switch } from "../../Field";
import type { SectionProps } from "./Settings";
import { useRecording } from "./useRecording";

/** Keys that work while the program is in front. */
export function Hotkeys({ options, change }: SectionProps) {
  /** The action that waits for keys to be pressed. */
  const [recording, setRecording] = useState<string | null>(null);
  const pressed = useRecording(recording, options.keys, (keys) => {
    if (keys && recording) change({ set: "gameKey", id: recording, keys });
    setRecording(null);
  });
  const nameOf = (key: number) => options.keys.find((k) => k.key === key)?.name ?? String(key);
  return (
    <>
      <p>
        Keys that work while you play. The game gets them too, so choose some that it does not use.
      </p>
      <Switch
        label="Hotkeys work"
        on={options.hotkeys}
        onChange={(on) => change({ set: "hotkeys", on })}
      />
      <Switch
        label="Hotkeys make sounds"
        on={options.sounds}
        onChange={(on) => change({ set: "sounds", on })}
      />
      <div className="scroll settings-keys">
        {options.gameKeys.map(({ id, title, names }) => {
          const now = recording === id;
          const same = options.gameKeys.find((k) => k.id !== id && k.names && k.names === names);
          return (
            <div key={id} className="setting">
              <span>{title}</span>
              <span className="taken">{same && `Also for ${same.title}`}</span>
              <button
                type="button"
                aria-label={`Keys of ${title}`}
                title="Click, then press the keys together. Escape stops."
                className={now ? "selected" : undefined}
                onClick={() => setRecording(now ? null : id)}
              >
                {now ? pressed.map(nameOf).join("+") || "Press keys…" : names || "none"}
              </button>
              <button
                type="button"
                disabled={!names}
                onClick={() => change({ set: "gameKey", id, keys: [] })}
              >
                None
              </button>
            </div>
          );
        })}
      </div>
    </>
  );
}
