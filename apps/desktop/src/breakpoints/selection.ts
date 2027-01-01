import type { BreakKind, BreakpointRow, Status, TouchRow, WatchRow } from "../protocol";

export const KINDS: Record<BreakKind, string> = {
  code: "Code runs",
  written: "Written",
  accessed: "Accessed",
};

/** What is picked in the list: the stop of the program, a watch or a breakpoint. */
export type Picked = { type: "stop" } | { type: "watch" | "breakpoint"; id: number };

export type Selected =
  | { type: "stop" }
  | { type: "watch"; watch: WatchRow; name: string; title: string; hits: TouchRow[] }
  | { type: "breakpoint"; breakpoint: BreakpointRow }
  | null;

/** What a watch is called: by the entry at its address, if there is one. */
export function watchName(status: Status, watch: WatchRow) {
  const entry = status.entries.find((e) => e.address === watch.address);
  return entry?.description || watch.location || watch.address;
}

export function watchTitle(status: Status, watch: WatchRow) {
  const name = watchName(status, watch);
  if (watch.collected) return `What the code at ${name} accesses`;
  return `What ${watch.access === "write" ? "writes to" : "accesses"} ${name}`;
}

/** Most often first. */
export const sorted = (hits: TouchRow[]) => hits.toSorted((a, b) => b.count - a.count);

/** What was picked, or else the first there is, as what was picked may be gone. */
export function selected(status: Status, picked: Picked | null): Selected {
  const watch =
    picked?.type === "watch" ? status.watches.find((w) => w.id === picked.id) : undefined;
  const breakpoint =
    picked?.type === "breakpoint" ? status.breakpoints.find((b) => b.id === picked.id) : undefined;
  if (picked?.type === "stop" && status.paused) return { type: "stop" };
  if (breakpoint) return { type: "breakpoint", breakpoint };
  const found = watch ?? status.watches[0];
  if (found) {
    return {
      type: "watch",
      watch: found,
      name: watchName(status, found),
      title: watchTitle(status, found),
      hits: sorted(found.found),
    };
  }
  const [first] = status.breakpoints;
  if (first) return { type: "breakpoint", breakpoint: first };
  return status.paused ? { type: "stop" } : null;
}

export const whereOf = (hit: TouchRow) =>
  hit.instruction
    ? (hit.instruction.location ?? hit.instruction.address)
    : (hit.nextLocation ?? hit.next);
