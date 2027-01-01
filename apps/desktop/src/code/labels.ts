import { useSyncExternalStore } from "react";
import type { CodeLine, FunctionRef } from "../protocol";

const NAMES = "scry-names";
const named = () => localStorage.getItem(NAMES) !== "off";
const listeners = new Set<() => void>();
const listenToNames = (changed: () => void) => {
  listeners.add(changed);
  return () => listeners.delete(changed);
};
const toggleNames = () => {
  localStorage.setItem(NAMES, named() ? "off" : "on");
  for (const changed of listeners) changed();
};

/**
 * Whether places are shown by function names, or as module+offset. One choice for all code in the
 * window, kept between starts.
 */
export const useNames = () => ({
  names: useSyncExternalStore(listenToNames, named),
  toggle: toggleNames,
});

interface Named {
  name: string | null;
  place: string | null;
}

/** None if nothing is known but the address. */
export const label = (of: Named, names: boolean) => (names ? (of.name ?? of.place) : of.place);

export const heading = (of: FunctionRef, names: boolean) =>
  `${label(of, names) ?? of.start}${of.guessed ? " (guessed start)" : ""}`;

/** Where a jump or call goes, if that is known. */
export function destination(line: CodeLine) {
  return line.target?.address;
}

/** Lines that follow each other in the same function. */
export function byFunction(lines: CodeLine[]) {
  const groups: { function: FunctionRef | null; lines: CodeLine[] }[] = [];
  for (const line of lines) {
    const last = groups.at(-1);
    if (last && last.function?.start === line.function?.start) last.lines.push(line);
    else groups.push({ function: line.function, lines: [line] });
  }
  return groups;
}
