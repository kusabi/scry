/** An object written out as JSON, line by line, so that it can be coloured and folded. */

import type { TreeRow } from "./model";

export type Tone = "number" | "text" | "null" | "bracket";

export interface JsonLine {
  depth: number;
  name: string | null;
  text: string;
  tone: Tone;
  comma: boolean;
  /** What starts in this line, if anything. */
  row: TreeRow | null;
}

const NUMBERS = new Set(["Byte", "2 Bytes", "4 Bytes", "8 Bytes", "Float", "Double"]);
/** As JSON has numbers. */
const PLAIN = /^-?(0|[1-9]\d*)(\.\d+)?(e[+-]?\d+)?$/i;

/** An address is text, for JSON has no hexadecimal numbers. */
export function jsonValue(kind: string, text: string | null): [string, Tone] {
  if (text === null || (kind === "Pointer" && text === "nothing")) return ["null", "null"];
  if (NUMBERS.has(kind) && PLAIN.test(text)) return [text, "number"];
  return [JSON.stringify(text), "text"];
}

export function jsonLines(rows: TreeRow[]): JsonLine[] {
  const out: JsonLine[] = [];
  const bracket = (depth: number, text: string): JsonLine => ({
    depth,
    name: null,
    text,
    tone: "bracket",
    comma: false,
    row: null,
  });
  out.push(bracket(0, "{"));
  /** The brackets that are open, innermost last. */
  const ends = ["}"];
  const inList: boolean[] = [false];
  rows.forEach((row, i) => {
    const next = rows[i + 1];
    const opens = next !== undefined && next.depth > row.depth;
    const line = row.place?.line;
    const [text, tone]: [string, Tone] = opens
      ? [row.list ? "[" : "{", "bracket"]
      : row.list
        ? [JSON.stringify(`${row.list.kind} × ${row.list.count}`), "text"]
        : jsonValue(line?.kind ?? "", line?.values[0] ?? null);
    const name = inList.at(-1) ? null : row.name;
    out.push({ depth: row.depth + 1, name, text, tone, comma: false, row });
    if (opens) {
      ends.push(row.list ? "]" : "}");
      inList.push(row.list !== null);
      return;
    }
    const stay = next ? next.depth + 1 : 0;
    while (ends.length > stay) {
      const end = ends.pop() ?? "}";
      inList.pop();
      out.push(bracket(ends.length, end));
    }
    const last = out.at(-1);
    if (next && last) last.comma = true;
  });
  if (rows.length === 0) out.push(bracket(0, "}"));
  return out;
}

/** The line and what is inside it, as text on its own. */
export function written(lines: JsonLine[], start = 0) {
  const first = lines[start];
  if (!first) return "";
  let end = start;
  if (first.tone === "bracket") {
    end = lines.findIndex((l, i) => i > start && l.depth === first.depth);
  }
  return lines
    .slice(start, end + 1)
    .map((line, i, all) => {
      const name = line.name !== null && i > 0 ? `${JSON.stringify(line.name)}: ` : "";
      const comma = line.comma && i < all.length - 1 ? "," : "";
      return `${"  ".repeat(line.depth - first.depth)}${name}${line.text}${comma}`;
    })
    .join("\n");
}
