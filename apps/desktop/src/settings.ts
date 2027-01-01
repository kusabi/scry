/**
 * What the user can change. The shell keeps it in a file, see src-tauri/src/settings.rs: this is
 * the same JSON, and a window that changes it tells the others.
 */

import { invoke } from "@tauri-apps/api/core";

export interface Settings {
  /** Command name to keys, like "Ctrl+N", or "none". A command not here has the keys it came with. */
  keys: Record<string, string>;
}

export const NONE = "none";

interface Loaded {
  text: string;
  problem: string | null;
}

const CHANNEL = "scry-settings";
let current: Settings = { keys: {} };
const listeners = new Set<() => void>();

export const settings = () => current;
export const onSettings = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

function parse(text: string): Settings {
  try {
    const keys: unknown = JSON.parse(text).keys;
    if (keys && typeof keys === "object") {
      const entries = Object.entries(keys).filter(([, v]) => typeof v === "string");
      return { keys: Object.fromEntries(entries) as Record<string, string> };
    }
  } catch {
    // Empty: nothing was set yet.
  }
  return { keys: {} };
}

function take(text: string) {
  current = parse(text);
  for (const listener of listeners) listener();
}

/** Reads the file, and from then on follows changes made in other windows. Resolves to what was wrong with the file. */
export async function loadSettings(): Promise<string | null> {
  const loaded = await invoke<Loaded>("get_settings");
  take(loaded.text);
  return loaded.problem;
}

const channel = new BroadcastChannel(CHANNEL);
channel.onmessage = () => {
  invoke<Loaded>("get_settings").then((loaded) => take(loaded.text));
};

/** Saves, and tells the other windows. Throws what the shell said if it did not work. */
export async function saveSettings(next: Settings) {
  await invoke<void>("set_settings", { text: JSON.stringify(next, null, 2) });
  take(JSON.stringify(next));
  channel.postMessage("changed");
}
