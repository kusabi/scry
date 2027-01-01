import { type KeyboardEvent, type PointerEvent, useRef } from "react";

/** How far an arrow key moves it, in pixels. */
const STEP = 20;

/** A line between two columns, to drag, or with `across` between two rows. */
export function Divider(props: {
  label: string;
  width: number;
  across?: boolean;
  /** By how much to the right, or down. */
  onStep: (by: number) => void;
  /** Gets where the middle of the divider should be, from the left of the window,
   * or with `across` from its top. */
  onDrag: (x: number) => void;
  onReset: () => void;
}) {
  /** From the pointer to the middle of the divider, so that it does not jump when grabbed. */
  const offset = useRef(0);
  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const box = event.currentTarget.getBoundingClientRect();
    offset.current = props.across
      ? box.top + box.height / 2 - event.clientY
      : box.left + box.width / 2 - event.clientX;
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      props.onDrag((props.across ? event.clientY : event.clientX) + offset.current);
    }
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const keys = props.across ? ["ArrowUp", "ArrowDown"] : ["ArrowLeft", "ArrowRight"];
    const step = [-STEP, STEP][keys.indexOf(event.key)];
    if (!step) return;
    event.preventDefault();
    props.onStep(step);
  };
  return (
    // biome-ignore lint/a11y/useSemanticElements: a rule cannot be moved
    <div
      className={props.across ? "divider across" : "divider"}
      role="separator"
      aria-orientation={props.across ? "horizontal" : "vertical"}
      aria-label={props.label}
      aria-valuenow={props.width}
      tabIndex={0}
      title="Drag to resize, double-click to reset"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onDoubleClick={props.onReset}
      onKeyDown={onKeyDown}
    />
  );
}
