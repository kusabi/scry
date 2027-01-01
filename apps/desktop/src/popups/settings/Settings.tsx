import { useState } from "react";
import { ask, closeWindow, useLook } from "../../engine";
import { Problem } from "../../Field";
import type { OptionDo, OptionsView } from "../../protocol";
import { AiAccess } from "./AiAccess";
import { Debugger } from "./Debugger";
import { Hotkeys } from "./Hotkeys";
import { Lua } from "./Lua";
import { Shortcuts } from "./Shortcuts";

/** What a section of the engine's settings gets. What is chosen counts at once. */
export interface SectionProps {
  options: OptionsView;
  change: (what: OptionDo) => Promise<void>;
}

const SECTIONS = {
  Shortcuts: null,
  Hotkeys,
  "Lua in scripts": Lua,
  Debugger,
  "AI access": AiAccess,
};
type Section = keyof typeof SECTIONS;

export function Settings() {
  const [section, setSection] = useState<Section>("Shortcuts");
  const [options, setOptions] = useState<OptionsView | null>(null);
  /** Why the engine does not answer, and why the last change failed. */
  const [lost, setLost] = useState("");
  const [problem, setProblem] = useState("");
  useLook("options", { type: "options" }, 500, (got) => {
    if ("data" in got) setOptions(got.data);
    setLost("error" in got ? got.error : "");
  });
  const change = async (what: OptionDo) => {
    try {
      await ask({ type: "option", ...what });
      setProblem("");
    } catch (error) {
      setProblem(String(error));
    }
    // Also after a failure: the setting may be kept all the same.
    await ask({ type: "options" }).then(setOptions, (error) => setLost(String(error)));
  };
  const Shown = SECTIONS[section];
  return (
    <div className="popup settings">
      <nav aria-label="Sections">
        {(Object.keys(SECTIONS) as Section[]).map((name) => (
          <button
            key={name}
            type="button"
            aria-current={name === section ? "page" : undefined}
            onClick={() => {
              setSection(name);
              setProblem("");
            }}
          >
            {name}
          </button>
        ))}
      </nav>
      <div className="section">
        <h2>{section}</h2>
        {Shown && <Problem text={problem || lost} />}
        {Shown ? options && <Shown options={options} change={change} /> : <Shortcuts />}
        <div className="buttons">
          <button type="button" className="primary" onClick={closeWindow}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
