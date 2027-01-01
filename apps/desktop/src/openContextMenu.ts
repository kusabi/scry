/**
 * Asks for the menu of a right click, which ContextMenu.tsx draws. A file of its own: one that
 * holds more than components cannot be swapped live, which loses who draws the menu.
 */

import type { MouseEvent } from "react";
import type { Items } from "./Menu";

export interface Asked {
  items: Items;
  x: number;
  y: number;
  /** By Shift+F10 or the menu key: an item is picked from the start. */
  byKey: boolean;
  /** When the menu goes, whether or not something was chosen. */
  onClose?: () => void;
}

let show: (asked: Asked) => void = () => {};

/** For the one that draws it. */
export function drawContextMenus(draw: (asked: Asked) => void) {
  show = draw;
}

/**
 * For `onContextMenu`. The keyboard has no pointer, so its menu opens at `row`. Select what was
 * clicked before or after this, in the same event: the menu shows what can be done with it.
 * A drop has a pointer too.
 */
export function openContextMenu(
  event: MouseEvent,
  items: Items,
  row?: Element | null,
  onClose?: () => void,
) {
  event.preventDefault();
  const byKey = event.type !== "drop" && event.button !== 2;
  const box = (row ?? event.currentTarget).getBoundingClientRect();
  const { clientX, clientY } = event;
  show({
    items,
    byKey,
    onClose,
    x: byKey ? box.left + 24 : clientX,
    y: byKey ? box.bottom : clientY,
  });
}
