/** What the menus of the menu bar and the right-click menus share: a list of commands. */

import { useLayoutEffect, useRef } from "react";
import { findCommand } from "./commands";

/**
 * The name of a command. Of "one|another", the one that is there now. A pair is a shorter name to
 * show, and the command. With `items` it opens a menu of its own. Null is a line between.
 */
export type Item = string | [label: string, command: string] | Submenu | null;
export type Items = Item[];
export interface Submenu {
  title: string;
  items: Items;
}

export const isSubmenu = (item: Item | undefined): item is Submenu =>
  !!item && typeof item === "object" && "items" in item;

export const nameOf = (item: string | [string, string]) =>
  typeof item === "string" ? item : item[1];

export const commandOf = (name: string) =>
  name
    .split("|")
    .map(findCommand)
    .find((c) => c !== undefined);

const canRun = (item: Item): boolean => {
  if (item === null) return false;
  if (isSubmenu(item)) return item.items.some(canRun);
  const command = commandOf(nameOf(item));
  return !!command && !command.disabled;
};

/** The item that an arrow key goes to: lines are passed over. */
export function stepItem(items: Items, at: number, step: number) {
  let next = at < 0 && step < 0 ? 0 : at;
  do next = (next + step + items.length) % items.length;
  while (items[next] === null);
  return next;
}

/** The submenu that is open, and the item of it that Enter runs. */
export interface Opened {
  n: number;
  at: number;
}

export function MenuItems(props: {
  items: Items;
  /** Number of the item that Enter runs. */
  at: number;
  onPoint: (at: number) => void;
  onRun: (name: string) => void;
  opened?: Opened | null;
  onPointInside?: (at: number) => void;
}) {
  return props.items.map((item, n) => {
    if (item === null) return <hr key={n} />;
    const sub = isSubmenu(item) ? item : null;
    const name = isSubmenu(item) ? null : nameOf(item);
    const command = name === null ? undefined : commandOf(name);
    const label = isSubmenu(item)
      ? item.title
      : typeof item === "string"
        ? (command?.name ?? item.split("|")[0])
        : item[0];
    const button = (
      <button
        type="button"
        role="menuitem"
        tabIndex={-1}
        key={label}
        aria-haspopup={sub ? "menu" : undefined}
        aria-expanded={sub ? props.opened?.n === n : undefined}
        className={props.at === n ? "at" : undefined}
        disabled={!canRun(item)}
        onMouseDown={(e) => e.preventDefault()}
        onMouseEnter={() => props.onPoint(n)}
        onClick={() => (name === null ? props.onPoint(n) : props.onRun(name))}
      >
        {command?.checked ? `✓ ${label}` : label}
        <kbd>{sub ? "▸" : (command?.keys ?? command?.listKeys)}</kbd>
      </button>
    );
    if (!sub) return button;
    return (
      <div key={label} className="sub">
        {button}
        {props.opened?.n === n && canRun(sub) && (
          <Beside label={sub.title}>
            <MenuItems
              items={sub.items}
              at={props.opened.at}
              onPoint={(at) => props.onPointInside?.(at)}
              onRun={props.onRun}
            />
          </Beside>
        )}
      </div>
    );
  });
}

/** A submenu: to the right of its item, or to the left where there is no room. */
function Beside(props: { label: string; children: React.ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const menu = box.current;
    if (!menu) return;
    const { right, bottom } = menu.getBoundingClientRect();
    if (right > innerWidth) Object.assign(menu.style, { left: "auto", right: "100%" });
    if (bottom > innerHeight) menu.style.marginTop = `${innerHeight - bottom - 4}px`;
  }, []);
  return (
    <div className="menu" role="menu" aria-label={props.label} ref={box}>
      {props.children}
    </div>
  );
}
