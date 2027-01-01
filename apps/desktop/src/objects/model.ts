/** What the parts of the page Objects share. */

import type { Request } from "../protocol";
import type { GlobalRow, KnownView, ObjectLine } from "../protocolTools";

/** What is open: a global of the table, or a place, perhaps seen as a type. */
export type Target = { global: number } | { way: string; type: string | null };

/** What a target comes to with what the table knows now. */
export interface Subject {
  /** Empty for a type of which no object is known. */
  way: string;
  type: string | null;
  global: GlobalRow | undefined;
}

export function subjectOf(target: Target, known: KnownView | undefined): Subject {
  const global =
    "global" in target ? known?.globals.find((g) => g.id === target.global) : undefined;
  const way = "global" in target ? (global?.way ?? "") : target.way;
  const named = "global" in target ? global?.typeName : target.type;
  // "Unknown", or a type that was taken away.
  const type = known?.types.some((t) => t.name === named) ? (named ?? null) : null;
  return { way, type, global };
}

/** In hexadecimal, with a sign if it is before the start. */
export const offsetText = (offset: number) =>
  `${offset < 0 ? "-" : ""}${Math.abs(offset).toString(16).toUpperCase()}`;

/** The way to a place in the object at `way`. */
export const placeWay = (way: string, offset: number) =>
  offset === 0 ? way : `${way}${offset < 0 ? "" : "+"}${offsetText(offset)}`;

/** The object that a place holds or points to, if there is one to open. */
export function inside(way: string, line: ObjectLine): Target | null {
  if (!way) return null;
  const here = placeWay(way, line.offset);
  if (line.kind === "Pointer") {
    return line.leads === null ? null : { way: `[${here}]`, type: line.typeName };
  }
  return line.typeName ? { way: here, type: line.typeName } : null;
}

/** The address of a place, from that of its object. Both as text, which keeps all of it. */
export function addressAt(object: string, offset: number) {
  const start = BigInt(`0x${object.replace(/^0x/i, "")}`);
  return BigInt.asUintN(64, start + BigInt(offset))
    .toString(16)
    .toUpperCase();
}

const NUMBERS = {
  Byte: "byte",
  "2 Bytes": "short",
  "4 Bytes": "int",
  "8 Bytes": "long",
  Float: "float",
  Double: "double",
} as const;

/** Whether a value of this type of field can be typed here. */
export const canWrite = (kind: string) =>
  kind in NUMBERS || kind === "Pointer" || kind === "String" || kind === "Array of byte";

const hexBytes = (bytes: Iterable<number>) =>
  Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join(" ");

/** What writes `text` to a place. Throws with what is wrong with it. */
export function writeRequest(line: ObjectLine, address: string, text: string): Request {
  const write = { type: "write", address, length: null } as const;
  if (line.kind in NUMBERS) {
    return { ...write, kind: NUMBERS[line.kind as keyof typeof NUMBERS], value: text };
  }
  if (line.kind === "Array of byte") return { ...write, kind: null, value: text };
  if (line.kind === "String") {
    const bytes = new TextEncoder().encode(text);
    // With its end, as the program expects one.
    if (bytes.length >= line.size) throw new Error(`At most ${line.size - 1} bytes of text fit.`);
    return { ...write, kind: null, value: hexBytes([...bytes, 0]) };
  }
  const digits = text.trim() === "nothing" ? "0" : text.trim().replace(/^0x/i, "");
  if (!/^[0-9a-f]{1,16}$/i.test(digits)) {
    throw new Error("A pointer is an address in hexadecimal.");
  }
  let to = BigInt(`0x${digits}`);
  const bytes = Array.from({ length: line.size }, () => {
    const byte = Number(to & 0xffn);
    to >>= 8n;
    return byte;
  });
  return { ...write, kind: null, value: hexBytes(bytes) };
}

/** The name that the next type without one gets, as the engine counts them. */
export function nextUnnamed(known: KnownView | undefined) {
  const numbers = (known?.types ?? []).map((t) => Number(/^Unnamed (\d+)$/.exec(t.name)?.[1] ?? 0));
  return `Unnamed ${Math.max(0, ...numbers) + 1}`;
}
