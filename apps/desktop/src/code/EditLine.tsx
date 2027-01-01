import { useState } from "react";
import { ask } from "../engine";
import type { CodeLine, Replacement } from "../protocol";
import { spaced } from "./patching";

/** A box to type another instruction over a line. Enter shows the bytes, Enter again writes. */
export function EditLine(props: {
  line: CodeLine;
  onWrite: (replacement: Replacement) => Promise<unknown>;
  onDone: () => void;
}) {
  const { line, onWrite, onDone } = props;
  const [text, setText] = useState(line.text);
  /** For the text as it is now. */
  const [shown, setShown] = useState<Replacement | null>(null);
  const [message, setMessage] = useState("");

  const submit = async () => {
    try {
      if (shown) {
        await onWrite(shown);
        onDone();
      } else {
        setShown(await ask({ type: "assemble", address: line.address, text }));
        setMessage("");
      }
    } catch (error) {
      setMessage(String(error));
    }
  };
  return (
    <div className="edit-line">
      <input
        // biome-ignore lint/a11y/noAutofocus: it was just asked for
        autoFocus
        className="mono"
        aria-label="New instruction"
        autoComplete="off"
        spellCheck={false}
        value={text}
        onFocus={(e) => e.target.select()}
        onChange={(e) => {
          setText(e.target.value);
          setShown(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") onDone();
          else if (e.key === "Enter") submit();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      />
      <button type="button" className={shown ? "primary" : undefined} onClick={submit}>
        {shown ? "Write" : "Show bytes"}
      </button>
      <button type="button" onClick={onDone}>
        Cancel
      </button>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      {shown && (
        <div className="preview">
          <span className="mono">
            {spaced(shown.expected)} → {spaced(shown.bytes)}
          </span>
          {shown.nops > 0 && (
            <small>
              {shown.nops} {shown.nops === 1 ? "byte" : "bytes"} filled up with nop
            </small>
          )}
          {shown.overwritten.length > 0 && (
            <span className="changed">
              Also overwrites {shown.overwritten.map((l) => `${l.address} ${l.text}`).join("; ")}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
