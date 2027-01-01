import { type Act, ask } from "../engine";
import type { BreakpointRow, WatchRow } from "../protocol";

/** Names of commands, which menus list too. */
export const TOGGLE = "Enable or disable selected breakpoint";
export const DELETE = "Delete selected breakpoint";

export type Target =
  { type: "watch"; watch: WatchRow } | { type: "breakpoint"; breakpoint: BreakpointRow };

export const isOn = (target: Target) =>
  target.type === "watch" ? target.watch.active : target.breakpoint.enabled;

export function toggle(act: Act, target: Target) {
  if (target.type === "breakpoint") {
    const { id, enabled } = target.breakpoint;
    return act(ask({ type: "setBreakpoint", id, enabled: !enabled }));
  }
  const { id, active } = target.watch;
  return act(ask({ type: active ? "stopWatch" : "resumeWatch", id }));
}

export function remove(act: Act, target: Target) {
  return target.type === "breakpoint"
    ? act(ask({ type: "removeBreakpoint", id: target.breakpoint.id }))
    : act(ask({ type: "removeWatch", id: target.watch.id }));
}
