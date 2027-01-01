import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ask } from "../engine";
import type { CodeLine } from "../protocol";

const BEFORE = 400;
const COUNT = 600;
/** How near to an end, in pixels, more is read. */
const NEAR = 600;

/**
 * The instructions around `address`. Scrolling near an end of them reads those around a line
 * further that way, so that there is no end to the code.
 */
export function useListing(
  address: string | undefined,
  /** Changes when the code or what is known of it does. */
  changes: string,
  code: RefObject<HTMLDivElement | null>,
  onMessage: (message: string) => void,
) {
  const [lines, setLines] = useState<CodeLine[]>([]);
  /** Where scrolling has taken the lines from `of`. */
  const [moved, setMoved] = useState<{ of: string; to: string } | null>(null);
  const around = moved && moved.of === address ? moved.to : address;
  /** A line on screen before new lines came, and how far down it was. */
  const kept = useRef<{ line: string; top: number } | null>(null);
  const reading = useRef(false);
  const rowOf = (line: string) =>
    code.current?.querySelector<HTMLElement>(`.line[data-address="${line}"]`);

  useEffect(() => setMoved(null), [address]);
  useEffect(() => {
    if (!around) return;
    let old = false;
    reading.current = true;
    ask({ type: "disassemble", address: around, before: BEFORE, count: COUNT }).then(
      (lines) => {
        if (old) return;
        reading.current = false;
        const box = code.current;
        const rows = Array.from(box?.querySelectorAll<HTMLElement>(".line") ?? []);
        const first = rows.find((r) => r.offsetTop >= (box?.scrollTop ?? 0));
        const line = first?.dataset.address;
        kept.current = line && box ? { line, top: first.offsetTop - box.scrollTop } : null;
        setLines(lines);
        onMessage("");
      },
      (error) => {
        if (old) return;
        reading.current = false;
        onMessage(String(error));
      },
    );
    return () => {
      old = true;
    };
  }, [around, changes]);
  // What was on screen stays where it was.
  useLayoutEffect(() => {
    const row = kept.current && rowOf(kept.current.line);
    if (row && kept.current && code.current) {
      code.current.scrollTop = row.offsetTop - kept.current.top;
    }
    kept.current = null;
  }, [lines]);

  const onScroll = () => {
    const box = code.current;
    if (!box || !address || reading.current) return;
    const up = box.scrollTop < NEAR;
    const down = box.scrollHeight - box.scrollTop - box.clientHeight < NEAR;
    const to = lines[Math.floor(lines.length * (down ? 0.7 : 0.2))]?.address;
    if ((up || down) && to) setMoved({ of: address, to });
  };
  return { lines, setLines, onScroll };
}
