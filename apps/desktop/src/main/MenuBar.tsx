import { useEffect, useRef, useState } from "react";
import { execute, namesStarting } from "../commands";
import { commandOf, MenuItems, stepItem } from "../Menu";

/**
 * Names of commands. Of "one|another", the one that is there now. "start*" is all that start so.
 * Null is a line between.
 */
const MENUS: { title: string; items: (string | null)[] }[] = [
  {
    title: "File",
    items: [
      "Select process…",
      "Detach from process",
      null,
      "New table",
      "Open table…",
      "Save table",
      "Save table as…",
      "Open recent: *",
      null,
      "Restart engine, losing the session",
      null,
      "Settings…",
      "Exit",
    ],
  },
  {
    title: "Edit",
    items: [
      "Undo table change",
      "Redo table change",
      null,
      "Edit value",
      "Edit description",
      "Edit address",
      "Edit value type",
      "Edit length",
      null,
      "Show value as signed",
      "Show value as unsigned",
      "Show value as hexadecimal",
      null,
      "Copy bytes",
      "Add bytes to table",
      "Undo write",
      null,
      "Replace with nothing|Replace found instruction with nothing",
      "Edit instruction",
      "Go to start of function",
      "Find code that uses it",
      "Find callers",
      "Find what it accesses",
      "Close code search",
      "Restore all changed code",
    ],
  },
  {
    title: "View",
    items: [
      "Show table",
      "Show code",
      "Show breakpoints",
      "Show scripts",
      "Show pointers",
      "Show functions",
      "Show trace",
      "Show objects",
      "Show metadata",
      null,
      "Show result in memory",
      "Show address in memory",
      "Show instruction in memory",
      "Show module+offset|Show function names",
      null,
      "Go to results",
      "Go to addresses",
      "Go to scan value",
      "Go to memory",
      null,
      "Reset pane widths",
    ],
  },
  {
    title: "Script",
    items: [
      "New script",
      "Write script for this code",
      null,
      "Turn script on or off",
      "Check script",
      "Find in script",
      "Comment script lines",
      "Stop timers of script",
      null,
      "Rename script",
      "Remove script",
      null,
      "Stop Lua",
      "Clear Lua console",
    ],
  },
  { title: "Help", items: ["Show all commands", null, "About Scry"] },
];

const itemsOf = (menu: number) =>
  (MENUS[menu]?.items ?? []).flatMap((item) =>
    item?.endsWith("*") ? namesStarting(item.slice(0, -1)) : [item],
  );

/** Alt and the first letter of a menu opens it. Keys keep going where they went before. */
export function MenuBar() {
  /** Numbers of the open menu, and of the item that Enter runs. */
  const [open, setOpen] = useState<number | null>(null);
  const [at, setAt] = useState(-1);
  const box = useRef<HTMLDivElement>(null);

  const show = (menu: number | null) => {
    setOpen(menu);
    setAt(-1);
  };
  const run = (item: string) => {
    show(null);
    execute(commandOf(item));
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const letter = event.altKey && !event.ctrlKey ? event.key.toUpperCase() : "";
      const named = letter ? MENUS.findIndex((m) => m.title.startsWith(letter)) : -1;
      const items = open === null ? [] : itemsOf(open);
      const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      const side = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
      if (named >= 0) {
        setOpen(named);
        setAt(0);
      } else if (open === null) return;
      else if (event.key === "Escape") show(null);
      else if (side) show((open + side + MENUS.length) % MENUS.length);
      else if (step) {
        setAt(stepItem(items, at, step));
      } else if (event.key === "Enter") {
        const item = items[at];
        if (item) run(item);
      } else return;
      event.preventDefault();
      event.stopPropagation();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!box.current?.contains(event.target as Node)) show(null);
    };
    const close = () => show(null);
    // Before anything in the page gets them.
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", close);
    };
  });

  return (
    <div className="menus" role="menubar" ref={box}>
      {MENUS.map(({ title }, i) => (
        <div key={title}>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            aria-haspopup="menu"
            aria-expanded={open === i}
            onMouseDown={(e) => {
              // What is selected or typed in keeps the focus.
              e.preventDefault();
              show(open === i ? null : i);
            }}
            onMouseEnter={() => open !== null && open !== i && show(i)}
          >
            {title}
          </button>
          {open === i && (
            <div className="menu" role="menu" aria-label={title}>
              <MenuItems items={itemsOf(i)} at={at} onPoint={setAt} onRun={run} />
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
