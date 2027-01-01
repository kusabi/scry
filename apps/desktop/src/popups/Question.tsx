import { useEffect, useState } from "react";
import { ask, closeWindow, useStatus } from "../engine";
import { onEnter, Problem } from "../Field";
import type { BoxView } from "../protocol";

/** Shows all the code of a script that wants to change the program, and asks whether it may. */
export function Question() {
  const { status } = useStatus();
  const [message, setMessage] = useState("");
  const question = status?.question;
  const gone = !!status && !question;
  useEffect(() => {
    if (gone) closeWindow();
  }, [gone]);
  if (!question) return null;
  const answer = (yes: boolean) =>
    ask({ type: "script", do: "answerQuestion", question: question.id, yes }).catch((error) =>
      setMessage(String(error)),
    );
  return (
    <div className="popup">
      <span>
        {question.timer ? "A timer of " : ""}"{question.name}" runs Lua that can change the program
        or the table. Allow it only if you trust where it comes from.
      </span>
      {question.writes.length > 0 && <small>It uses {question.writes.join(", ")}.</small>}
      <div className="scroll">
        {question.parts.map((part, i) => (
          <section key={i}>
            <h3>{part.title}</h3>
            <pre className="preview mono">{part.code}</pre>
          </section>
        ))}
      </div>
      <Problem text={message} />
      <div className="buttons">
        <button type="button" className="primary" onClick={() => answer(true)}>
          Allow
        </button>
        <button type="button" onClick={() => answer(false)}>
          Do not run it
        </button>
      </div>
    </div>
  );
}

/** A message or question that a script shows. */
export function ScriptBox() {
  const { status } = useStatus();
  const box = status?.luaBox;
  const gone = !!status && !box;
  useEffect(() => {
    if (gone) closeWindow();
  }, [gone]);
  // Another box starts over with its own text.
  return box ? <Box key={box.id} box={box} /> : null;
}

function Box({ box }: { box: BoxView }) {
  const [text, setText] = useState(box.input ?? "");
  const [message, setMessage] = useState("");
  const answer = (button: number | null) =>
    ask({ type: "script", do: "answerBox", question: box.id, button, text }).catch((error) =>
      setMessage(String(error)),
    );
  return (
    <div className="popup">
      <small>{box.from}</small>
      {box.caption && <h2>{box.caption}</h2>}
      <div className="scroll">
        <span className={box.warning ? "notice" : undefined}>{box.text}</span>
      </div>
      {box.input !== null && (
        <input
          aria-label={box.text}
          // biome-ignore lint/a11y/noAutofocus: the window is there to type in
          autoFocus
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => onEnter(e, () => answer(box.buttons[0]?.result ?? null))}
        />
      )}
      <Problem text={message} />
      <div className="buttons">
        {box.buttons.map((button, i) => (
          <button
            key={button.label}
            type="button"
            className={i === 0 ? "primary" : undefined}
            onClick={() => answer(button.result)}
          >
            {button.label}
          </button>
        ))}
      </div>
    </div>
  );
}
