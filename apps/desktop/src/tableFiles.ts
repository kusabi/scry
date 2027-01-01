/**
 * New, open and save of the table. Before something would be lost, a popup asks: it finds what
 * it is asked about in the storage that all windows share, and then does it.
 */

import { ask, chooseFile, openWindow } from "./engine";
import { finish, leave } from "./leaving";
import { keepDrafts } from "./scripts/drafts";

/** What loses the table, or `nothing` if it is only about saving. */
export type Action = "new" | "open" | "restart" | "exit" | "nothing";

export interface Pending {
  action: Action;
  /** The file to open. */
  path?: string;
  /** A file that holds something else than the table was made from: to be overwritten? */
  conflict?: string;
}

const PENDING = "scry-pending";
export const pending = (): Pending =>
  JSON.parse(localStorage.getItem(PENDING) ?? '{"action":"nothing"}');

function askUser(about: Pending) {
  localStorage.setItem(PENDING, JSON.stringify(about));
  return openWindow({ type: "unsaved", quitting: false });
}

const table = async () => (await ask({ type: "status", rows: null })).table;

/** Does it, after the user has agreed to lose what is unsaved, if anything. */
export async function proceed({ action, path }: Pending) {
  if (action === "new") await ask({ type: "newTable", discard: true });
  if (action === "restart") await leave("restart");
  // The shell asks about changed code, if closing detaches.
  if (action === "exit") await finish("exit");
  if (action === "open" && path) await ask({ type: "openTable", path, discard: true });
}

async function unlessUnsaved(about: Pending) {
  await keepDrafts();
  if ((await table()).unsaved) await askUser(about);
  else await proceed(about);
}

export const newTable = () => unlessUnsaved({ action: "new" });
/** The file is chosen before anything is asked: cancelling there leaves nothing to answer. */
export async function openTable(path?: string) {
  const chosen = path ?? (await chooseFile(false));
  if (chosen) await unlessUnsaved({ action: "open", path: chosen });
}
export const restartEngine = () => unlessUnsaved({ action: "restart" });

/**
 * Saves to the file of the table, or one the user chooses. Resolves to false if nothing was
 * saved: the user cancelled, or must first say whether to overwrite, and then comes the action.
 */
export async function save(about: Pending, as = false): Promise<boolean> {
  await keepDrafts();
  const current = (await table()).path;
  if (as || !current) {
    const path = await chooseFile(true);
    // The dialog has asked about a file that is there.
    return path ? ask({ type: "saveTable", path, overwrite: true }) : false;
  }
  if (await ask({ type: "saveTable", path: null, overwrite: false })) return true;
  await askUser({ ...about, conflict: current });
  return false;
}

export const overwrite = () => ask({ type: "saveTable", path: null, overwrite: true });
