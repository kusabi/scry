import { useCallback, useEffect, useState } from "react";
import { type Act, ask } from "../engine";
import type { ModuleRow } from "../protocol";

/** As the From and To boxes hold them. To is the first address after the module. */
const rangeOf = ({ base, size }: ModuleRow) => ({
  from: base,
  to: (BigInt(`0x${base}`) + BigInt(size)).toString(16).toUpperCase(),
});

/** Fills From and To with where a module is. */
export function ModuleSelect(props: {
  pid: number | undefined;
  act: Act;
  from: string;
  to: string;
  onChoose: (from: string, to: string) => void;
}) {
  const { pid, act, from, to } = props;
  const [modules, setModules] = useState<ModuleRow[]>([]);

  const list = useCallback(async () => {
    const doing = ask({ type: "modules" });
    if (await act(doing)) setModules(await doing);
  }, [act]);
  // Another process has other modules.
  useEffect(() => {
    setModules([]);
    if (pid !== undefined) list();
  }, [pid, list]);

  const chosen = modules.findIndex((m) => {
    const range = rangeOf(m);
    return range.from === from && range.to === to;
  });
  return (
    <select
      aria-label="Module"
      value={chosen >= 0 ? chosen : from || to ? "own" : ""}
      // Modules come and go: they are looked up again when the list is about to be opened.
      onFocus={() => pid !== undefined && list()}
      onChange={(e) => {
        const module = modules[Number(e.target.value)];
        const range = e.target.value && module ? rangeOf(module) : { from: "", to: "" };
        props.onChoose(range.from, range.to);
      }}
    >
      <option value="">All memory</option>
      {(from || to) && chosen < 0 && (
        <option value="own" disabled>
          Own range
        </option>
      )}
      {modules.map((m, i) => (
        <option key={m.base} value={i}>
          {m.name}
        </option>
      ))}
    </select>
  );
}
