/**
 * Everything the user can do in the main window, by name. Shortcuts and the command palette, a
 * window of its own, both take it from here: a new action needs a command, and nothing more.
 */

import { useEffect } from "react";
import { flushSync } from "react-dom";
import { closeWindow, openWindow } from "./engine";
import { loadSettings, NONE, settings } from "./settings";

/** The pages of the main window, one for each tool. */
export type Page =
  | "table"
  | "code"
  | "breakpoints"
  | "scripts"
  | "pointers"
  | "functions"
  | "trace"
  | "objects"
  | "metadata";

export interface Command {
  name: string;
  /** Like "Ctrl+N" or "F7". Works anywhere in the window. */
  keys?: string;
  /** Works only in the list it belongs to, which sees to it itself. Just shown. */
  listKeys?: string;
  /** Cannot be done now. */
  disabled?: boolean;
  /** Of a setting that is on or off: its menu item has a mark while it is on. */
  checked?: boolean;
  /** Where it happens: shown first. */
  page?: Page;
  run: () => unknown;
}

/** What the palette gets to see of a command. `keys` are those in use, `defaultKeys` the first. */
export type Listed = Omit<Command, "run"> & { defaultKeys?: string };

type Message =
  { type: "list" } | { type: "listed"; commands: Listed[] } | { type: "run"; name: string };

const CHANNEL = "scry-commands";
const groups = new Map<string, Command[]>();
/** With the keys the user chose, if any. */
const all = (): (Command & { defaultKeys?: string })[] =>
  [...groups.values()].flat().map((c) => {
    const chosen = settings().keys[c.name];
    if (chosen === undefined) return { ...c, defaultKeys: c.keys };
    return { ...c, keys: chosen === NONE ? undefined : chosen, defaultKeys: c.keys };
  });

export const findCommand = (name: string) => all().find((c) => c.name === name);
export const namesStarting = (prefix: string) =>
  all()
    .map((c) => c.name)
    .filter((name) => name.startsWith(prefix));

/** Offers commands for as long as a component is there. `page` is where they all happen. */
export function useCommands(group: string, commands: Command[], page?: Page) {
  useEffect(() => {
    groups.set(
      group,
      commands.map((c) => ({ page, ...c })),
    );
    return () => {
      groups.delete(group);
    };
  });
}

/** Like "Ctrl+Shift+A", or "" for a key that is only a modifier. */
export function keysOf(event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey">) {
  if (["Control", "Shift", "Alt", "Meta"].includes(event.key)) return "";
  const key =
    event.key === " " ? "Space" : event.key.length === 1 ? event.key.toUpperCase() : event.key;
  return `${event.ctrlKey ? "Ctrl+" : ""}${event.shiftKey ? "Shift+" : ""}${key}`;
}

let showPage: (page: Page) => void = () => {};

export function execute(command?: Command) {
  if (!command || command.disabled) return;
  const { page } = command;
  // At once, as nothing can get the focus on a page that is hidden.
  if (page) flushSync(() => showPage(page));
  command.run();
}

/** For the main window: shortcuts, and what the palette asks for. */
export function useShortcuts(show: (page: Page) => void) {
  useEffect(() => {
    showPage = show;
  }, [show]);
  useEffect(() => {
    // Until it is read, the keys are those that came with the commands.
    loadSettings().catch(() => {});
    const onKeyDown = (event: KeyboardEvent) => {
      const keys = keysOf(event);
      if (!keys) return;
      const command = all().find((c) => c.keys === keys);
      if (!command) return;
      // In a text box they undo typing, and a list may have used them for itself.
      const typing = (event.target as Element).closest?.("input, textarea, [contenteditable]");
      if ((keys === "Ctrl+Z" || keys === "Ctrl+Y") && (typing || event.defaultPrevented)) return;
      // Else the browser does something of its own, like printing.
      event.preventDefault();
      execute(command);
    };
    const channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = ({ data }: MessageEvent<Message>) => {
      if (data.type === "run") execute(findCommand(data.name));
      if (data.type === "list") {
        const commands: Listed[] = all().map(({ run: _, ...listed }) => listed);
        channel.postMessage({ type: "listed", commands } satisfies Message);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      channel.close();
    };
  }, []);
}

export const openPalette = () => openWindow({ type: "commands" });
export const openSettings = () => openWindow({ type: "settings" });

/** For the palette: asks the main window. */
export function listCommands(onListed: (commands: Listed[]) => void) {
  const channel = new BroadcastChannel(CHANNEL);
  channel.onmessage = ({ data }: MessageEvent<Message>) => {
    if (data.type === "listed") onListed(data.commands);
  };
  channel.postMessage({ type: "list" } satisfies Message);
  return () => channel.close();
}

export async function runCommand(name: string) {
  const channel = new BroadcastChannel(CHANNEL);
  channel.postMessage({ type: "run", name } satisfies Message);
  channel.close();
  await closeWindow();
}
