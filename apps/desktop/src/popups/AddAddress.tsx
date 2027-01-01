import { type FormEvent, useState } from "react";
import { ask, closeWindow } from "../engine";
import type { ValueType } from "../protocol";
import { KindSelect } from "../values";

export function AddAddress() {
  const [address, setAddress] = useState("");
  const [kind, setKind] = useState<ValueType>("int");
  const [message, setMessage] = useState("");

  const add = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await ask({ type: "addAddress", address, kind });
      await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };
  return (
    <form className="popup" onSubmit={add}>
      <label>
        Address: hexadecimal, module+offset or module.Function
        <input
          // biome-ignore lint/a11y/noAutofocus: the window is there to type in
          autoFocus
          className="mono"
          autoComplete="off"
          spellCheck={false}
          value={address}
          onChange={(e) => setAddress(e.target.value)}
        />
      </label>
      <label>
        Value type
        <KindSelect value={kind} onChange={setKind} />
      </label>
      <span className="message" role="alert">
        {message}
      </span>
      <div className="buttons">
        <button type="submit" className="primary">
          Add
        </button>
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </form>
  );
}
