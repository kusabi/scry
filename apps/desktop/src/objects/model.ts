/** What the parts of the page Data share. */

import type { Request } from "../protocol";
import type { GlobalEdit, GlobalRow, KnownView, ObjectLine, ObjectNode } from "../protocolTools";

/** What is looked at: a place, perhaps as a structure. Picking something known only fills this in. */
export interface Target {
  /** Empty for a structure of which no object is known. */
  way: string;
  type: string | null;
}

/** An address inside brackets: what is at the end of a pointer. */
const POINTER = /^\[(.*)\]$/;

/** The global that is there. */
export const globalAt = (way: string, known: KnownView | undefined) =>
  way ? known?.globals.find((g) => g.way === way) : undefined;

/** A global as it is, for a request that changes some of it. */
export const editOf = (global: GlobalRow): GlobalEdit => ({
  name: global.name,
  // Left empty, it keeps the pointer path it may have.
  address: "",
  typeName: global.typeName,
  pointer: global.pointer,
  kind: global.kind,
  note: global.note,
});

/** What keeps a place as a new global. */
export function newGlobal({ way, type }: Target, known: KnownView | undefined): GlobalEdit {
  const taken = new Set(known?.globals.map((g) => g.name));
  let number = 1;
  while (taken.has(`Global ${number}`)) number++;
  const pointer = pointerOf(way);
  return {
    name: `Global ${number}`,
    address: pointer ?? way,
    typeName: type ?? "Unknown",
    pointer: pointer !== null,
    kind: "4 Bytes",
    note: "",
  };
}

/** Where the pointer is that a way ends with, if it is one pointer: `[a]+[b]` is not. */
export function pointerOf(way: string) {
  const inner = POINTER.exec(way)?.[1];
  if (inner === undefined) return null;
  let depth = 0;
  for (const letter of inner) {
    if (letter === "[") depth++;
    if (letter === "]" && --depth < 0) return null;
  }
  return inner;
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

/** An offset typed in hexadecimal, or null. */
export function parseOffset(text: string) {
  const digits = /^([+-]?)(?:0x)?([0-9a-f]+)$/i.exec(text.trim());
  return digits ? Number.parseInt(`${digits[1]}${digits[2]}`, 16) : null;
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

/** What of a place is changed where it stands. */
export type Cell = "offset" | "name" | "type" | "length" | "value";

/** A place in an object, and what one can do with it: the same in every view. */
export interface Place {
  key: string;
  line: ObjectLine;
  way: string;
  address: string | null;
  /** The structure that a field for it belongs to. None while that has no name. */
  of: string | null;
  /** The first of a list, which has the offset and name of all. */
  first: ObjectLine;
  /** How many the list has: 1 if it is none. */
  count: number;
  into: Target | null;
}

const ITEM = /\[\d+\]$/;
/** The name of the field: that of an item in a list without its number. */
export const fieldName = (place: Place) =>
  place.count > 1 ? place.line.name.replace(ITEM, "") : place.line.name;

/** `prefix` keeps the places of one object apart from those of others. */
export function placesOf(
  lines: ObjectLine[],
  object: { way: string; address: string | null; of: string | null },
  prefix = "",
): Place[] {
  const lists = new Map<number, { first: ObjectLine; count: number }>();
  for (const line of lines) {
    if (line.field === null) continue;
    const list = lists.get(line.field);
    if (list) list.count++;
    else lists.set(line.field, { first: line, count: 1 });
  }
  const taken = new Set<string>();
  return lines.map((line) => {
    // By its offset: it stays the same place when it gets a name.
    let key = `${prefix}${line.offset}`;
    while (taken.has(key)) key += "'";
    taken.add(key);
    const { first, count } = (line.field !== null && lists.get(line.field)) || {
      first: line,
      count: 1,
    };
    const { way, address, of } = object;
    return {
      key,
      line,
      first,
      count,
      of,
      way: way && placeWay(way, line.offset),
      address: address && addressAt(address, line.offset),
      into: inside(way, line),
    };
  });
}

/** A line of an object that is written out, with what is in it below. */
export interface TreeRow {
  key: string;
  depth: number;
  name: string;
  /** None for the line above a list. */
  place: Place | null;
  /** What the line above a list says of it. */
  list: { kind: string; count: number; offset: number } | null;
  canOpen: boolean;
  isOpen: boolean;
  /** What to turn to open it: the way for the engine, or the key of a list. */
  turn: string;
}

/** The fields of the first object, and of those in it that are open. */
export function treeOf(nodes: ObjectNode[], open: ReadonlySet<string>): TreeRow[] {
  const rows: TreeRow[] = [];
  const add = (node: ObjectNode, prefix: string, depth: number) => {
    const object = { way: node.way, address: node.address, of: node.typeName };
    const places = placesOf(
      node.lines.map((l) => l.line),
      object,
      prefix,
    );
    const addPlace = (place: Place, at: number, name: string, depth: number) => {
      const line = node.lines[at];
      const inner = line?.to == null ? undefined : nodes[line.to];
      rows.push({
        key: place.key,
        depth,
        name,
        place,
        list: null,
        canOpen: line?.leads ?? false,
        isOpen: !!inner,
        turn: line?.way ?? "",
      });
      if (inner) add(inner, `${place.key}/`, depth + 1);
    };
    for (const [at, place] of places.entries()) {
      const { line, first, count } = place;
      if (count === 1) {
        addPlace(place, at, line.name || `+${offsetText(line.offset)}`, depth);
        continue;
      }
      const key = `${prefix}list${first.offset}/${first.field}`;
      if (line === first) {
        const name = fieldName(place) || `+${offsetText(first.offset)}`;
        const list = { kind: typeText(first), count, offset: first.offset };
        const isOpen = open.has(key);
        rows.push({ key, depth, name, place: null, list, canOpen: true, isOpen, turn: key });
      }
      if (open.has(key)) addPlace(place, at, ITEM.exec(line.name)?.[0] ?? line.name, depth + 1);
    }
  };
  if (nodes[0]) add(nodes[0], "", 0);
  return rows;
}

export const typeText = (line: ObjectLine) =>
  line.typeName ? (line.kind === "Pointer" ? `${line.typeName} *` : line.typeName) : line.kind;

/** Whether its size is not clear from its type. */
export const hasLength = (kind: string) => kind === "String" || kind === "Array of byte";
