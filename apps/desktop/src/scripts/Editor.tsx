import {
  type KeyboardEvent,
  type MouseEvent,
  type Ref,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { colour } from "./words";

/** Height of a line in pixels. The style sheet gets it from here. */
const LINE = 17;
/** From the top of the box to the first line. */
const TOP = 6;
/** Lines ready above and below those in sight. */
const SPARE = 5;

export interface EditorHandle {
  focus: () => void;
  /** Chooses a line, from 1, and brings it into sight. */
  goTo: (line: number) => void;
  /** Puts code on lines of its own below the one with the cursor. */
  insert: (code: string) => void;
  /** Makes a comment of the chosen lines, or what they were before. */
  comment: () => void;
  /** Chooses the next or previous place with this text. False if there is none. */
  find: (text: string, back: boolean) => boolean;
  /** What is chosen, if that is the text to find, becomes the other one. */
  replace: (text: string, by: string) => void;
  replaceAll: (text: string, by: string) => number;
}

const lower = (text: string) => text.toLowerCase();

/** A text with numbered lines and colours. Undo is that of the box: all changes go through it. */
export function Editor(props: {
  handle: Ref<EditorHandle>;
  label: string;
  text: string;
  /** All of it is Lua. Else the parts between `{$lua}` and `{$asm}`. */
  lua: boolean;
  /** Without colours. */
  plain?: boolean;
  /** The line to mark, from 1. */
  mistake: number | null;
  onChange: (text: string) => void;
  onLeave: () => void;
  onKey: (event: KeyboardEvent) => void;
  onMenu: (event: MouseEvent) => void;
}) {
  const { text, lua, plain, mistake, onChange } = props;
  const box = useRef<HTMLTextAreaElement>(null);
  const [sight, setSight] = useState({ top: 0, left: 0, height: 2000 });
  const lines = useMemo(() => text.split("\n"), [text]);
  const coloured = useMemo(() => (plain ? [] : colour(lines, lua)), [lines, lua, plain]);
  const digits = String(lines.length).length;
  const from = Math.max(0, Math.floor(sight.top / LINE) - SPARE);
  const to = Math.min(lines.length, Math.ceil((sight.top + sight.height) / LINE) + SPARE);

  /** As if typed, so that Ctrl+Z takes it back. */
  const type = (start: number, end: number, by: string) => {
    const at = box.current;
    if (!at) return;
    at.focus();
    at.setSelectionRange(start, end);
    if (by) document.execCommand("insertText", false, by);
    else document.execCommand("delete");
  };
  const show = (at: number) => {
    const area = box.current;
    if (!area) return;
    const line = area.value.slice(0, at).split("\n").length - 1;
    const top = line * LINE;
    if (top < area.scrollTop || top + 2 * LINE > area.scrollTop + area.clientHeight) {
      area.scrollTop = top - area.clientHeight / 3;
    }
  };
  /** From the start of the first chosen line to the end of the last one. */
  const chosenLines = (area: HTMLTextAreaElement) => {
    const start = area.value.lastIndexOf("\n", area.selectionStart - 1) + 1;
    const end = area.value.indexOf("\n", Math.max(area.selectionEnd - 1, start));
    return [start, end < 0 ? area.value.length : end] as const;
  };
  const change = (each: (line: string) => string) => {
    const area = box.current;
    if (!area) return;
    const [start, end] = chosenLines(area);
    const by = area.value.slice(start, end).split("\n").map(each).join("\n");
    type(start, end, by);
    area.setSelectionRange(start, start + by.length);
  };

  useImperativeHandle(props.handle, () => ({
    focus: () => box.current?.focus(),
    goTo: (line) => {
      const area = box.current;
      if (!area) return;
      const all = area.value.split("\n");
      const start = all.slice(0, line - 1).join("\n").length + (line > 1 ? 1 : 0);
      area.focus();
      area.setSelectionRange(start, start + (all[line - 1]?.length ?? 0));
      show(start);
    },
    insert: (code) => {
      const area = box.current;
      if (!area) return;
      const start = area.value.lastIndexOf("\n", area.selectionStart - 1) + 1;
      const end = area.value.indexOf("\n", start);
      const stop = end < 0 ? area.value.length : end;
      const empty = area.value.slice(start, stop).trim() === "";
      type(empty ? start : stop, stop, empty ? code : `\n${code}`);
    },
    comment: () => {
      const area = box.current;
      if (!area) return;
      const [start, end] = chosenLines(area);
      const line = area.value.slice(0, start).split("\n").length - 1;
      const mark = coloured[line]?.lua ? "--" : "//";
      const all = area.value.slice(start, end).split("\n");
      const marked = all.every((l) => !l.trim() || l.trim().startsWith(mark));
      change((l) => {
        if (!l.trim()) return l;
        return marked ? l.replace(mark, "") : mark + l;
      });
    },
    find: (what, back) => {
      const area = box.current;
      if (!area || !what) return false;
      const all = lower(area.value);
      const word = lower(what);
      const here = back ? area.selectionStart - 1 : area.selectionEnd;
      let at = back ? (here < 0 ? -1 : all.lastIndexOf(word, here)) : all.indexOf(word, here);
      // Around the end.
      if (at < 0) at = back ? all.lastIndexOf(word) : all.indexOf(word);
      if (at < 0) return false;
      area.setSelectionRange(at, at + word.length);
      show(at);
      return true;
    },
    replace: (what, by) => {
      const area = box.current;
      if (!area) return;
      const { selectionStart: start, selectionEnd: end, value } = area;
      if (what && lower(value.slice(start, end)) === lower(what)) type(start, end, by);
    },
    replaceAll: (what, by) => {
      const area = box.current;
      if (!area || !what) return 0;
      const all = lower(area.value);
      const word = lower(what);
      let [out, at, count] = ["", 0, 0];
      for (let to = all.indexOf(word); to >= 0; to = all.indexOf(word, at)) {
        out += area.value.slice(at, to) + by;
        at = to + word.length;
        count++;
      }
      if (count > 0) type(0, all.length, out + area.value.slice(at));
      return count;
    },
  }));

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    props.onKey(event);
    if (event.defaultPrevented || event.key !== "Tab" || event.ctrlKey) return;
    event.preventDefault();
    const { selectionStart, selectionEnd, value } = event.currentTarget;
    const many = value.slice(selectionStart, selectionEnd).includes("\n");
    if (event.shiftKey) change((line) => line.replace(/^( {1,2}|\t)/, ""));
    else if (many) change((line) => (line ? `  ${line}` : line));
    else type(selectionStart, selectionEnd, "  ");
  };
  return (
    <div
      className="editor"
      style={{ "--digits": `${digits}ch`, "--high": `${LINE}px` } as React.CSSProperties}
    >
      <div className="numbers" aria-hidden="true">
        <div style={{ translate: `0 ${TOP - sight.top}px` }}>
          {lines.slice(from, to).map((_, i) => (
            <span
              key={from + i}
              className={from + i + 1 === mistake ? "mistake" : undefined}
              style={{ top: (from + i) * LINE }}
            >
              {from + i + 1}
            </span>
          ))}
        </div>
      </div>
      <div className="text">
        <div
          className="op colors"
          aria-hidden="true"
          style={{ translate: `${-sight.left}px ${TOP - sight.top}px` }}
        >
          {lines.slice(from, to).map((line, i) => (
            <div
              key={from + i}
              className={`${coloured[from + i]?.lua ? "lua" : ""} ${from + i + 1 === mistake ? "mistake" : ""}`}
              style={{ top: (from + i) * LINE }}
            >
              {plain
                ? line
                : coloured[from + i]?.parts.map(([part, kind], n) => (
                    <span key={n} className={kind || undefined}>
                      {part}
                    </span>
                  ))}
            </div>
          ))}
        </div>
        <textarea
          ref={box}
          aria-label={props.label}
          spellCheck={false}
          wrap="off"
          value={text}
          onChange={(e) => onChange(e.target.value)}
          onBlur={props.onLeave}
          onKeyDown={onKeyDown}
          onContextMenu={props.onMenu}
          onScroll={(e) => {
            const { scrollTop, scrollLeft, clientHeight } = e.currentTarget;
            setSight({ top: scrollTop, left: scrollLeft, height: clientHeight });
          }}
        />
      </div>
    </div>
  );
}
