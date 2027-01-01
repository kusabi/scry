import { useState } from "react";
import { type Act, ask } from "../engine";
import { Field, Head, Problem, Segments } from "../Field";
import type { StudyView } from "../protocol";

/** A script that Scry writes for a line of code, before it is added to the table. */
export function Written(props: {
  study: StudyView;
  act: Act;
  /** With the new script, or none. */
  onDone: (id: number | null) => void;
}) {
  const { study, act, onDone } = props;
  const [name, setName] = useState("");
  const [byBytes, setByBytes] = useState(true);
  const { script } = study;
  const usual = script ? `Change ${script.name}` : "";
  const find = (byBytes: boolean) => {
    setByBytes(byBytes);
    act(ask({ type: "script", do: "study", address: study.address, byBytes }));
  };
  const leave = async (id: number | null) => {
    await ask({ type: "script", do: "cancelStudy" });
    onDone(id);
  };
  const add = async () => {
    if (!script) return;
    let id: number | null = null;
    const adding = async () => {
      const description = name.trim() || usual;
      const { text } = script;
      id = await ask({ type: "addScript", description, text, parent: null, before: null });
    };
    if (await act(adding())) await leave(id);
  };
  return (
    <>
      <Head title={`New script for ${script?.place ?? study.address}`} />
      <div className="fields">
        <Field label="Name" value={name} hint={usual} onChange={setName} onEnter={add} />
        <div className="labelled">
          <span>How it finds its place</span>
          <Segments
            label="How it finds its place"
            value={byBytes}
            onChange={find}
            options={[
              [true, "By its bytes", "May still work after the program is updated"],
              [false, "By its address", "Works only for this version of the program"],
            ]}
          />
        </div>
        <Problem text={study.problem} />
        {script?.warnings.map((text) => (
          <p key={text} className="notice">
            {text}
          </p>
        ))}
        {!script && !study.problem && <progress aria-label="Writing the script" />}
        {script && <pre className="preview mono">{script.text}</pre>}
      </div>
      <div className="actions control">
        <button type="button" className="primary grow" disabled={!script} onClick={add}>
          Add to table
        </button>
        <button type="button" onClick={() => leave(null)}>
          Cancel
        </button>
      </div>
    </>
  );
}
