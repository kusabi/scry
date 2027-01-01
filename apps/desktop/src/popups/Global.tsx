/** All of a global at once: what it is called, where it is and what is there. */

import { useState } from "react";
import { ask, closeWindow, useAnswer } from "../engine";
import { Field, Problem, Switch } from "../Field";
import { nextUnnamed } from "../objects/model";
import type { GlobalEdit, GlobalRow, KnownView } from "../protocolTools";

/** Choices that no structure has as its name: a plain value, and a new structure. */
const VALUE = "-";
const NEW = "+";

/** Without an `id`, a new one. */
export function Global({ id }: { id: number | null }) {
  const { data: known } = useAnswer("known", { type: "known" }, 500);
  const global = known?.globals.find((g) => g.id === id);
  if (!known) return null;
  if (id !== null && !global) return <p className="empty">This global is not in the table.</p>;
  return <Form global={global} known={known} />;
}

function Form({ global, known }: { global: GlobalRow | undefined; known: KnownView }) {
  const was = {
    name: global?.name ?? "",
    address: global?.address ?? "",
    what: global ? (global.typeName ?? VALUE) : "Unknown",
    pointer: global?.pointer ?? true,
    kind: global?.kind ?? "4 Bytes",
    note: global?.note ?? "",
  };
  const [problem, setProblem] = useState("");
  const [edits, setEdits] = useState<Partial<typeof was>>({});
  const now = { ...was, ...edits };
  const change = (to: Partial<typeof was>) => setEdits({ ...edits, ...to });
  const kinds = known.kinds.filter((k) => k.name !== "Pointer");

  const save = async () => {
    const name = now.name.trim();
    if (!name || !now.address.trim()) return;
    const what = now.what === NEW ? nextUnnamed(known) : now.what;
    const edit: GlobalEdit = {
      name,
      // Left as it is, it keeps the pointer path it may have.
      address: global && edits.address === undefined ? "" : now.address,
      typeName: what === VALUE ? null : what,
      pointer: what !== VALUE && now.pointer,
      kind: now.kind,
      note: now.note,
    };
    try {
      await ask({ type: "object", do: "editGlobal", id: global?.id ?? null, change: edit });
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
      <Field label="Name of the global" value={now.name} onChange={(name) => change({ name })} />
      <Field
        label="Address"
        hint="game.exe+1A2B"
        mono
        value={now.address}
        onChange={(address) => change({ address })}
      />
      <label>
        What is there
        <select
          aria-label="What is there"
          value={now.what}
          onChange={(e) => change({ what: e.target.value })}
        >
          <option value={VALUE}>A single value</option>
          <option value="Unknown">An object, not known yet</option>
          <option value={NEW}>An object of a new structure</option>
          {known.types.map((t) => (
            <option key={t.id} value={t.name}>
              {t.name}
            </option>
          ))}
          {now.what !== VALUE &&
            now.what !== "Unknown" &&
            now.what !== NEW &&
            !known.types.some((t) => t.name === now.what) && (
              <option value={now.what}>{now.what}</option>
            )}
        </select>
      </label>
      {now.what === VALUE ? (
        <label>
          Value type
          <select
            aria-label="Value type"
            value={now.kind}
            onChange={(e) => change({ kind: e.target.value })}
          >
            {!kinds.some((k) => k.name === now.kind) && (
              <option value={now.kind}>{now.kind}</option>
            )}
            {kinds.map((k) => (
              <option key={k.name} value={k.name}>
                {k.name}
              </option>
            ))}
          </select>
        </label>
      ) : (
        <Switch
          label="The address holds a pointer to it"
          on={now.pointer}
          onChange={(pointer) => change({ pointer })}
        />
      )}
      <label>
        Note
        <textarea rows={3} value={now.note} onChange={(e) => change({ note: e.target.value })} />
      </label>
      <Problem text={problem} />
      <span className="gap" />
      <div className="buttons">
        <button
          type="submit"
          className="primary"
          disabled={!now.name.trim() || !now.address.trim()}
        >
          {global ? "Save" : "Add global"}
        </button>
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </form>
  );
}
