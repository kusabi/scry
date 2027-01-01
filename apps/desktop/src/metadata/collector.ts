/** Scry's own code in the program: asked for here, and warned about before it first goes in. */

import { ask, openWindow } from "../engine";
import type { ClassName } from "../protocol";

/** What to do once the user has said yes, for the popup, which is a window of its own. */
export interface Wanted {
  pid: number;
  compile: { class: ClassName; method: number } | null;
}

const KEY = "scry-collector";

export const wanted = (): Wanted | null => JSON.parse(localStorage.getItem(KEY) ?? "null");

/** Compiles a method, or only attaches. `accepted`: the user knows the risks already. */
export function askCollector(want: Wanted, accepted: boolean) {
  if (!accepted) {
    localStorage.setItem(KEY, JSON.stringify(want));
    return openWindow({ type: "collector" });
  }
  return ask(
    want.compile
      ? { type: "class", do: "compile", ...want.compile }
      : { type: "class", do: "attachCollector", accepted: false },
  );
}
