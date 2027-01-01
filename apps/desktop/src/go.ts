/** Going from one page to another, to show something there. */

import { useEffect, useRef } from "react";
import type { Page } from "./commands";
import type { ValueType } from "./protocol";

export type Goal =
  | { page: "code"; address: string }
  | { page: "memory"; address: string }
  | { page: "breakpoints" }
  /**
   * The object at an address or at the end of a pointer path, perhaps seen as a type of the table.
   * Without a way, only the type.
   */
  | { page: "objects"; way: string; type?: string }
  /** A script of the table. Without `id`, the one that is being written for a line of code. */
  | { page: "scripts"; id: number | null }
  | { page: "pointers"; name: string; entry: number | null; address: string; kind: ValueType }
  | { page: "functions"; address: string }
  | { page: "trace"; from: string; place: string };

const listeners = new Set<(goal: Goal) => void>();

export const goTo = (goal: Goal) => {
  for (const listener of listeners) listener(goal);
};

/** Every page is there all the time, so each can take in what is meant for it while it is hidden. */
export function useGoals(onGoal: (goal: Goal) => void) {
  const latest = useRef(onGoal);
  latest.current = onGoal;
  useEffect(() => {
    const listener = (goal: Goal) => latest.current(goal);
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, []);
}

/** The bytes of a page that shows memory are on the page Code. */
export const pageOf = (goal: Goal): Page => (goal.page === "memory" ? "code" : goal.page);
