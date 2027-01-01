import { useEffect, useRef, useState } from "react";
import { type Act, ask } from "../engine";
import type { RegisterRow, RegistersView, StackWord, Status } from "../protocol";
import { useHandlers } from "../useHandlers";

const WORDS = 256;

/** The registers and the stack of the stopped program. Both are null while it runs. */
export function useStopped(status: Status, act: Act) {
  const { paused } = status;
  const [registers, setRegisters] = useState<RegistersView | null>(null);
  const [words, setWords] = useState<StackWord[]>([]);
  const [message, setMessage] = useState("");
  /** What each register held in the view before, to mark what changed. */
  const before = useRef(new Map<string, string>());
  const was = useRef(new Map<string, string>());
  const key = paused ? `${paused.thread}/${paused.address}` : "";
  /** Goes up when a register was changed, as the address may stay the same. */
  const [edits, setEdits] = useState(0);

  useEffect(() => {
    if (!key) {
      setRegisters(null);
      setWords([]);
      setMessage("");
      return;
    }
    let old = false;
    Promise.all([ask({ type: "registers" }), ask({ type: "stackWords", count: WORDS })]).then(
      ([view, words]) => {
        if (old) return;
        before.current = was.current;
        const all = [...view.general, view.flags, ...view.control, ...view.x87, ...view.vector];
        was.current = new Map(all.map((r) => [r.name, r.hex]));
        setRegisters(view);
        setWords(words);
        setMessage("");
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [key, edits]);

  const { set, changed } = useHandlers({
    set: async (name: string, value: string) => {
      if (await act(ask({ type: "setRegister", name, value }))) setEdits((n) => n + 1);
    },
    changed: (row: RegisterRow) =>
      before.current.size > 0 && before.current.get(row.name) !== row.hex,
  });
  return { registers: paused ? registers : null, words, message, set, changed };
}
