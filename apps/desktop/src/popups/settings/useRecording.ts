import { useEffect, useRef, useState } from "react";
import type { KeyName } from "../../protocol";

const ESCAPE = 27;
/** Ctrl, Shift and Alt come first in the name of a combination. */
const FIRST = [17, 16, 18];
/** Mouse buttons as the page numbers them, and as Windows does. Left and right press things. */
const MOUSE: Record<number, number> = { 1: 4, 3: 5, 4: 6 };
/** Buttons of a controller in the page's order, as Windows numbers them: see `PAD` in keys.rs. */
const PAD = [
  0x5800, 0x5801, 0x5802, 0x5803, 0x5805, 0x5804, 0x5806, 0x5807, 0x5815, 0x5814, 0x5816, 0x5817,
  0x5810, 0x5811, 0x5812, 0x5813,
];

const padsDown = () =>
  navigator
    .getGamepads()
    .flatMap((pad) => pad?.buttons.map((b, i) => (b.pressed ? PAD[i] : undefined)) ?? [])
    .filter((key) => key !== undefined);

/**
 * Keys, mouse buttons and controller buttons that are pressed together, as Windows numbers them.
 * They are chosen once one is let go. Answers null when Escape or another window ends it.
 */
export function useRecording(
  /** What they are for. Null while nothing is recorded. */
  what: string | null,
  choices: KeyName[],
  onDone: (keys: number[] | null) => void,
) {
  const [pressed, setPressed] = useState<number[]>([]);
  const latest = useRef({ choices, onDone });
  latest.current = { choices, onDone };
  useEffect(() => {
    if (what === null) return;
    let keys: number[] = [];
    let ended = false;
    const end = (chosen: number[] | null) => {
      if (ended) return;
      ended = true;
      latest.current.onDone(chosen);
    };
    const down = (key: number | undefined) => {
      if (key === undefined || keys.includes(key)) return;
      if (!latest.current.choices.some((c) => c.key === key)) return;
      const place = (k: number) => (FIRST.includes(k) ? FIRST.indexOf(k) : FIRST.length);
      keys = [...keys, key].sort((a, b) => place(a) - place(b) || a - b);
      setPressed(keys);
    };
    const up = (key: number | undefined) => {
      // One that was down before this began is none of it.
      if (key === undefined || !keys.includes(key)) return;
      end(keys.length === 1 && key === ESCAPE ? null : keys);
    };
    // Nothing else may happen with the keys, such as Space pressing the button again.
    const stop = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
    };
    const onKey = (event: KeyboardEvent) => {
      stop(event);
      // Windows' own number, which no other field of the event has.
      if (event.type === "keyup") up(event.keyCode);
      else if (!event.repeat) down(event.keyCode);
    };
    const onMouse = (event: MouseEvent) => {
      const key = MOUSE[event.button];
      if (key === undefined) return;
      stop(event);
      if (event.type === "mouseup") up(key);
      else down(key);
    };
    const onBlur = () => end(null);

    // A controller has no events for its buttons.
    let held = padsDown();
    let frame = requestAnimationFrame(function look() {
      const now = padsDown();
      for (const key of now) if (!held.includes(key)) down(key);
      for (const key of held) if (!now.includes(key)) up(key);
      held = now;
      if (!ended) frame = requestAnimationFrame(look);
    });
    const listening = new AbortController();
    const options = { capture: true, signal: listening.signal };
    window.addEventListener("keydown", onKey, options);
    window.addEventListener("keyup", onKey, options);
    window.addEventListener("mousedown", onMouse, options);
    window.addEventListener("mouseup", onMouse, options);
    window.addEventListener("blur", onBlur, options);
    return () => {
      ended = true;
      cancelAnimationFrame(frame);
      listening.abort();
      setPressed([]);
    };
  }, [what]);
  return pressed;
}
