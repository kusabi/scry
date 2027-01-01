/** Leaving the program. If Scry changed its code, a popup first asks what to do with that. */

import { ask, exitApp, openWindow, stopEngine, type Then } from "./engine";
import type { Status } from "./protocol";

/** Whether there is something to ask. A program that has ended took its changes with it. */
export const isChanged = (status: Status) =>
  !!status.process?.running && status.patches.length + status.scriptsOn.length > 0;

export async function leave(then: Then) {
  if (isChanged(await ask({ type: "status", rows: null }))) {
    await openWindow({ type: "detach", then });
  } else {
    await finish(then);
  }
}

/** What is left to do once the user was asked. */
export async function finish(then: Then) {
  if (then === "detach") await ask({ type: "detach", keepPatches: false });
  if (then === "restart") await stopEngine();
  if (then === "exit") await exitApp();
}
