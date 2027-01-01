import { useState } from "react";

/** Enter keeps the text, Escape or leaving drops it. */
export function TextBox(props: {
  start: string;
  label?: string;
  onSave: (text: string) => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState(props.start === "??" ? "" : props.start);
  return (
    <input
      // biome-ignore lint/a11y/noAutofocus: it was just asked for
      autoFocus
      aria-label={props.label}
      spellCheck={false}
      value={text}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter") props.onSave(text);
        if (e.key === "Escape") props.onCancel();
      }}
      onBlur={props.onCancel}
    />
  );
}
