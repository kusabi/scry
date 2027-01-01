/** What a function is called, takes and returns, and notes about it. */

import { useState } from "react";
import { tellNoted } from "../code/noted";
import { ask, closeWindow, useAnswer } from "../engine";
import { Field, Problem } from "../Field";
import type { FunctionRow } from "../protocol";

export function FunctionProperties({ address }: { address: string }) {
  const { data, problem } = useAnswer("functions", { type: "functions" }, 500);
  if (!data) return <Problem text={problem} />;
  return <Form address={address} of={data.find((f) => f.address === address)} />;
}

function Form({ address, of }: { address: string; of: FunctionRow | undefined }) {
  const was = { signature: of?.signature ?? "", note: of?.note ?? "" };
  const [edits, setEdits] = useState<Partial<typeof was>>({});
  const [problem, setProblem] = useState("");
  const now = { ...was, ...edits };
  const signature = now.signature.trim();
  const note = now.note.trimEnd();
  // The first line is the name, so notes alone would become one.
  const unnamed = !signature && !!note;

  const save = async () => {
    if (unnamed) return;
    const header = note ? `${signature}\n${note}` : signature;
    try {
      await ask({ type: "setComment", address, comment: null, header });
      tellNoted();
      await closeWindow();
    } catch (error) {
      setProblem(String(error));
    }
  };

  return (
    <form
      className="popup"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      <Field
        label="What it is called, takes and returns"
        hint="void Player::hit(int damage)"
        mono
        value={now.signature}
        onChange={(signature) => setEdits({ ...edits, signature })}
      />
      <label>
        Notes
        <textarea
          rows={8}
          value={now.note}
          onChange={(e) => setEdits({ ...edits, note: e.target.value })}
        />
      </label>
      <small className="mono">{of?.place ?? address}</small>
      <Problem text={problem} />
      <span className="gap" />
      <div className="buttons">
        <button type="submit" className="primary" disabled={unnamed}>
          Save
        </button>
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </form>
  );
}
