import { type KeyboardEvent, useState } from "react";
import type { CodeLine } from "../protocol";

/** Boxes for the comments of a line. Enter saves, Ctrl+Enter in the text above, Escape leaves. */
export function CommentBox(props: {
  line: CodeLine;
  onSave: (comment: string, header: string) => Promise<boolean>;
  onDone: () => void;
}) {
  const { line, onSave, onDone } = props;
  const [comment, setComment] = useState(line.comment ?? "");
  const [header, setHeader] = useState(line.header ?? "");
  const save = async () => {
    if (await onSave(comment.trim(), header.trimEnd())) onDone();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const newLine = event.currentTarget.tagName === "TEXTAREA" && !event.ctrlKey;
    if (event.key === "Escape") onDone();
    else if (event.key === "Enter" && !newLine) save();
    else {
      // The arrows and Ctrl+C are those of the text.
      event.stopPropagation();
      return;
    }
    event.preventDefault();
    event.stopPropagation();
  };
  return (
    <div className="edit-line">
      <textarea
        className="mono"
        aria-label="Text above the line"
        placeholder="Above the line: name of a function, notes"
        rows={3}
        spellCheck={false}
        value={header}
        onChange={(e) => setHeader(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <input
        // biome-ignore lint/a11y/noAutofocus: it was just asked for
        autoFocus
        className="mono"
        aria-label="Comment beside the line"
        placeholder="Beside the line"
        autoComplete="off"
        spellCheck={false}
        value={comment}
        onChange={(e) => setComment(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <button type="button" className="primary" onClick={save}>
        Save
      </button>
      <button type="button" onClick={onDone}>
        Cancel
      </button>
    </div>
  );
}
