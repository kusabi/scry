import { ask } from "../engine";
import type { Address, ValueType } from "../protocol";

/** How a place of this size is added to the table. Others are added as bytes. */
const KINDS: Record<number, ValueType> = { 1: "byte", 2: "short", 4: "int", 8: "long" };

/** Puts a place in memory that an instruction worked with in the table. */
export function addToTable(place: { address: Address; size: number }) {
  const { address, size } = place;
  const kind = KINDS[size];
  return kind
    ? ask({ type: "addAddress", address, kind })
    : ask({ type: "addRange", address, kind: "bytes", length: size });
}
