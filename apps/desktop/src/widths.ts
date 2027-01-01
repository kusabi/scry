import { useState } from "react";

/** Widths that the user changes, in pixels. They are kept under `name`. */
export function useWidths(name: string, usual: number[], least: number) {
  const key = `widths-${name}`;
  const [widths, setWidths] = useState<number[]>(() => {
    try {
      const kept = JSON.parse(localStorage.getItem(key) ?? "");
      if (kept.length === usual.length && kept.every((w: unknown) => Number(w) >= least)) {
        return kept;
      }
    } catch {
      // Nothing was kept yet.
    }
    return usual;
  });
  const set = (column: number, width: number) => {
    const next = widths.with(column, Math.round(Math.max(least, width)));
    setWidths(next);
    localStorage.setItem(key, JSON.stringify(next));
  };
  const reset = (column: number) => set(column, usual[column] ?? least);
  const resetAll = () => {
    setWidths(usual);
    localStorage.removeItem(key);
  };
  return { widths, set, reset, resetAll };
}
