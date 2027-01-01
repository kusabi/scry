import { type Act, ask } from "../engine";
import type { CodeLine } from "../protocol";

/** Puts `nop`s where the instruction is, if it is still what was seen. */
export function replaceWithNothing(act: Act, line: CodeLine) {
  const bytes = "90".repeat(line.bytes.length / 2);
  return act(ask({ type: "patch", address: line.address, expected: line.bytes, bytes }));
}

export const spaced = (bytes: string) => bytes.replace(/..(?=.)/g, "$& ");
