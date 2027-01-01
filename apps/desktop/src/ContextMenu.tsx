/** The menu of a right click. A window has one, and what was clicked says what is in it. */

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { execute } from "./commands";
import {
  commandOf,
  isSubmenu,
  MenuItems,
  nameOf,
  type Opened,
  type Submenu,
  stepItem,
} from "./Menu";
import { type Asked, drawContextMenus } from "./openContextMenu";

export function ContextMenu() {
  const [asked, setAsked] = useState<Asked | null>(null);
  const [at, setAt] = useState(-1);
  const [opened, setOpened] = useState<Opened | null>(null);
  /** Commands learn of a new selection only after it is drawn, so the menu comes after that. */
  const [ready, setReady] = useState<Asked | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const open = asked !== null && ready === asked;

  useEffect(() => {
    drawContextMenus((next) => {
      setAsked(next);
      setAt(next.byKey ? 0 : -1);
      setOpened(null);
    });
  }, []);
  useEffect(() => asked?.onClose, [asked]);
  // After the effects of what was drawn before this, which includes its commands.
  useEffect(() => setReady(asked), [asked]);
  // Kept inside the window.
  useLayoutEffect(() => {
    const menu = box.current;
    if (!open || !menu) return;
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(asked.x, innerWidth - width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(asked.y, innerHeight - height - 4))}px`;
  });

  const run = (name: string) => {
    setAsked(null);
    execute(commandOf(name));
  };
  const point = (n: number) => {
    setAt(n);
    setOpened(isSubmenu(asked?.items[n]) ? { n, at: -1 } : null);
  };
  useEffect(() => {
    if (!asked) return;
    const close = () => setAsked(null);
    const onKeyDown = (event: KeyboardEvent) => {
      const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      const parent = opened && asked.items[opened.n];
      const items =
        isSubmenu(parent ?? undefined) && parent ? (parent as Submenu).items : asked.items;
      const now = opened ? opened.at : at;
      const move = (to: number) => (opened ? setOpened({ ...opened, at: to }) : setAt(to));
      const item = items[now];
      if (step) move(stepItem(items, now, step));
      else if ((event.key === "Enter" || event.key === "ArrowRight") && isSubmenu(item)) {
        setOpened({ n: now, at: 0 });
      } else if (event.key === "Enter" && item && !isSubmenu(item)) run(nameOf(item));
      else if ((event.key === "Escape" || event.key === "ArrowLeft") && opened) setOpened(null);
      else if (event.key === "Escape") close();
      // A shortcut closes the menu and does what it always does.
      else if (!event.key.startsWith("Arrow")) return close();
      event.preventDefault();
      event.stopPropagation();
    };
    const outside = (event: Event) => {
      if (!box.current?.contains(event.target as Node)) close();
    };
    // Before anything in the page gets them.
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("wheel", outside, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("wheel", outside, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  });

  if (!open) return null;
  return (
    <div className="menu context" role="menu" ref={box} onContextMenu={(e) => e.preventDefault()}>
      <MenuItems
        items={asked.items}
        at={at}
        onPoint={point}
        onRun={run}
        opened={opened}
        onPointInside={(to) => opened && setOpened({ ...opened, at: to })}
      />
    </div>
  );
}
