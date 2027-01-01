/** How memory is shown and addressed. Addresses are `bigint`: a number cannot hold them all. */

import type { ValueType } from "../protocol";

export const PER_ROW = 32;
const LAST = (1n << 64n) - 1n;

export type ShowAs = "bytes" | Exclude<ValueType, "byte" | "text" | { bits: unknown }>;

export const SHOW_AS: [ShowAs, string, number][] = [
  ["bytes", "Bytes", 1],
  ["short", "2 bytes", 2],
  ["int", "4 bytes", 4],
  ["long", "8 bytes", 8],
  ["float", "Float", 4],
  ["double", "Double", 8],
];

export const widthOf = (as: ShowAs) => SHOW_AS.find(([a]) => a === as)?.[2] ?? 1;

export const hex = (address: bigint) => address.toString(16).toUpperCase();

/** Null unless it is a hexadecimal address. */
export function parseAddress(text: string) {
  const digits = /^\s*(?:0x)?([0-9a-f]{1,16})\s*$/i.exec(text)?.[1];
  return digits ? BigInt(`0x${digits}`) : null;
}

export const clamp = (address: bigint, last: bigint = LAST) =>
  address < 0n ? 0n : address > last ? last : address;

export const hexByte = (byte: number) => byte.toString(16).toUpperCase().padStart(2, "0");

/** As the engine reads it back: signed, as values are elsewhere. */
export function showValue(bytes: Uint8Array, as: ShowAs) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (as === "bytes") return hexByte(view.getUint8(0));
  if (as === "short") return String(view.getInt16(0, true));
  if (as === "int") return String(view.getInt32(0, true));
  if (as === "long") return String(view.getBigInt64(0, true));
  const real = as === "float" ? view.getFloat32(0, true) : view.getFloat64(0, true);
  return String(Number(real.toPrecision(as === "float" ? 7 : 15)));
}

export const showChar = (byte: number) =>
  byte >= 0x20 && byte < 0x7f ? String.fromCharCode(byte) : "·";
