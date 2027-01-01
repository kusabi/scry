import { useEffect, useState } from "react";
import { type Act, ask } from "../engine";
import type { BreakpointRow } from "../protocol";

/** A box for the condition. A mistake in it is said while typing, and it is kept when it is right. */
export function Condition(props: { breakpoint: BreakpointRow; act: Act }) {
  const { breakpoint, act } = props;
  const saved = breakpoint.condition ?? "";
  const [text, setText] = useState(saved);
  const [mistake, setMistake] = useState("");
  const [editing, setEditing] = useState(false);
  // What the engine has, unless the user is in the middle of typing.
  useEffect(() => {
    if (!editing) setText(saved);
  }, [saved, editing]);
  useEffect(() => {
    if (text.trim() === "") {
      setMistake("");
      return;
    }
    let current = true;
    const timer = window.setTimeout(() => {
      ask({ type: "checkCondition", condition: text }).then(
        () => current && setMistake(""),
        (error) => current && setMistake(String(error)),
      );
    }, 200);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [text]);
  const keep = async () => {
    setEditing(false);
    if (text.trim() === saved || mistake) return;
    const condition = text.trim() === "" ? null : text.trim();
    await act(ask({ type: "setCondition", id: breakpoint.id, condition }));
  };
  return (
    <>
      <input
        type="text"
        className={mistake ? "condition invalid" : "condition"}
        placeholder="Condition, such as rcx == [game.exe+10]"
        aria-label="Condition"
        aria-invalid={!!mistake}
        value={text}
        spellCheck={false}
        onFocus={() => setEditing(true)}
        onChange={(event) => setText(event.target.value)}
        onBlur={keep}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
          if (event.key === "Escape") {
            setText(saved);
            event.currentTarget.blur();
          }
        }}
      />
      {mistake && (
        <span className="message" role="alert">
          {mistake}
        </span>
      )}
    </>
  );
}
