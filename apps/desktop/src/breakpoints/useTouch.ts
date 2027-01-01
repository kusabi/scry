import { useEffect, useState } from "react";
import { ask } from "../engine";
import type { TouchRow, TouchView } from "../protocol";

/** What the instruction of a hit worked with, the latest time it ran. */
export function useTouch(watch: number | undefined, hit: TouchRow | undefined) {
  const [touch, setTouch] = useState<{ of: string; view: TouchView } | null>(null);
  const [message, setMessage] = useState("");
  const next = hit?.next;
  const of = `${watch}/${next}`;

  // Again when it ran again: the latest time is what is shown.
  useEffect(() => {
    setMessage("");
    if (watch === undefined || next === undefined) return;
    let old = false;
    ask({ type: "touch", watch, next }).then(
      (view) => old || setTouch({ of: `${watch}/${next}`, view }),
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [watch, next, hit?.count]);

  // That of the hit before is not shown for this one.
  return { view: touch?.of === of ? touch.view : null, message };
}
