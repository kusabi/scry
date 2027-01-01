import { useState } from "react";
import type { CodeLine } from "../protocol";

interface Selection {
  /** The line the keys and the single-line commands are about. */
  picked: string | null;
  /** Where a range starts from. */
  anchor: string | null;
  /** Those selected, when not just the picked one. They stay when scrolled out of what is read. */
  chosen: ReadonlyMap<string, CodeLine>;
}

const only = (at: string | null): Selection => ({ picked: at, anchor: at, chosen: new Map() });

/** Which lines of code are selected: one, a range with Shift, or any with Ctrl. */
export function useLineSelection(lines: CodeLine[]) {
  const [{ picked, chosen }, set] = useState(only(null));
  const line = lines.find((l) => l.address === picked);

  const pick = (to: string | null, how?: { shiftKey: boolean; ctrlKey: boolean }) =>
    set((now) => {
      if (how?.shiftKey) {
        const from = lines.findIndex((l) => l.address === (now.anchor ?? now.picked));
        const end = lines.findIndex((l) => l.address === to);
        if (from >= 0 && end >= 0) {
          const range = lines.slice(Math.min(from, end), Math.max(from, end) + 1);
          const chosen = new Map(range.map((l) => [l.address, l]));
          return { ...now, picked: to, chosen };
        }
      }
      if (how?.ctrlKey) {
        const chosen = new Map(now.chosen);
        const before = lines.find((l) => l.address === now.picked);
        if (!chosen.size && before) chosen.set(before.address, before);
        const clicked = lines.find((l) => l.address === to);
        if (to && !chosen.delete(to) && clicked) chosen.set(to, clicked);
        return chosen.size ? { picked: to, anchor: to, chosen } : only(null);
      }
      return only(to);
    });

  const isSelected = (at: string) => (chosen.size ? chosen.has(at) : at === picked);
  /** By address, each as it is now if it is still read. */
  const selected = chosen.size
    ? [...chosen.values()]
        .map((old) => lines.find((l) => l.address === old.address) ?? old)
        .sort((a, b) => (BigInt(`0x${a.address}`) < BigInt(`0x${b.address}`) ? -1 : 1))
    : line
      ? [line]
      : [];
  return { picked, line, chosen, selected, isSelected, pick };
}
