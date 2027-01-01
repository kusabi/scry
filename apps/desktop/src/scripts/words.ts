/** What one can write in a script, for its menus: only what Scry can run. */

export interface Help {
  /** What is put into the script, on lines of its own. */
  code: string;
  about: string;
}

const COMMANDS: [code: string, about: string][] = [
  ["aobscanmodule(place,game.exe,48 8B ?? 05)", "Finds code by its bytes in one module"],
  ["aobscan(place,48 8B ?? 05)", "The same in all memory, which is slow"],
  ["aobscanregion(place,from,to,48 8B ?? 05)", "The same between two places"],
  ["alloc(newmem,$1000,place)", "Makes memory for your code, near a place"],
  ["dealloc(newmem)", "Gives that memory back, below [DISABLE]"],
  ["label(return)", "Makes a name for a place in this script"],
  ["registersymbol(place)", "Lets the table and other scripts use a name"],
  ["unregistersymbol(place)", "Takes such a name away, below [DISABLE]"],
  ["define(gold,rbx+10)", "Puts a text wherever the name stands"],
  ["assert(place,48 8B 05)", "Stops the script unless these bytes are there"],
  ["readmem(place,5)", "Copies bytes of the program to here"],
  ["reassemble(place)", "Copies an instruction to here, so that it still works"],
  ["fullaccess(place,$1000)", "Lets the program write to and run this memory"],
  ["createthread(newmem)", "Runs code of yours at once. It has to end with ret"],
  ["db 90 90", "Bytes. dw, dd and dq are for 2, 4 and 8 bytes"],
  ["dd #100", "A whole number. Without the # it is hexadecimal"],
  ["dd (float)1.5", "A number with a point. (double) goes with dq"],
];

const INSTRUCTIONS: [code: string, about: string][] = [
  ["mov eax,[rbx+10]", "Reads a value from memory into a register"],
  ["mov [rbx+10],eax", "Writes a register to memory"],
  ["mov [rbx+10],#100", "Writes a number, here 4 bytes"],
  ["add eax,5", "Adds. sub takes away"],
  ["imul eax,eax,2", "Multiplies"],
  ["cmp eax,0", "Compares, for the jump after it"],
  ["je place", "Jumps when equal; jne when not, jg when greater, jl when less"],
  ["jmp place", "Jumps always"],
  ["nop", "Does nothing, in place of what you take out"],
  ["push rax", "Keeps a register, so that you can use it. pop gets it back"],
  ["movss xmm0,[rbx+10]", "The same as mov for a float; movsd for a double"],
  ["mulss xmm0,[rbx+10]", "Multiplies a float; addss adds, subss takes away"],
];

const LUA: [code: string, about: string][] = [
  ["{$lua}\n\n{$asm}", "What is between them is Lua"],
  ["if syntaxcheck then return end", "Ends the Lua here when the script is only checked"],
  ["local at = getAddressSafe('game.exe+1234')", "The address of a name, or nil"],
  ["local at = AOBScanModuleUnique('game.exe', '48 8B ?? 05')", "Finds bytes in a module, or nil"],
  ["local value = readInteger(at)", "4 bytes. Also readByte, readSmallInteger and readQword"],
  ["local value = readFloat(at)", "Also readDouble"],
  ["local value = readPointer(at)", "The address that stands there"],
  ["local text = readString(at, 32)", "A text of at most so many letters"],
  ["writeInteger(at, 100)", "Changes the program, so it asks first. Also writeFloat and others"],
  ["registerSymbol('place', at)", "Lets the table and other scripts use a name"],
  ["unregisterSymbol('place')", "Takes such a name away, below [DISABLE]"],
  ["local gold = getAddressList().getMemoryRecordByDescription('Gold')", "An entry by its name"],
  ["gold.Value = 100", "Changes a value, and asks first. Read it the same way: it is text"],
  ["gold.Active = true", "Turns an entry on, or off with false. It asks first"],
  ["print(string.format('%X', at))", "Shows it in the messages, here in hexadecimal"],
];

const helps = (all: [string, string][]): Help[] => all.map(([code, about]) => ({ code, about }));

export const HELP = [
  { title: "Insert command", items: helps(COMMANDS) },
  { title: "Insert instruction", items: helps(INSTRUCTIONS) },
  { title: "Insert Lua", items: helps(LUA) },
];

const WORDS = new Set([
  ...COMMANDS.map(([code]) => code.split(/[( ]/)[0] ?? ""),
  ..."dw dq include loadbinary globalalloc struct ends endstruct try except loadlibrary".split(" "),
]);
const LUA_WORDS = new Set(
  "and break do else elseif end false for function if in local nil not or repeat return then true until while".split(
    " ",
  ),
);
const REGISTER =
  /^([re]?(ax|bx|cx|dx|si|di|sp|bp|ip)|[abcd][lh]|(si|di|sp|bp)l|r(8|9|1[0-5])[dwb]?|[xy]mm\d+|st)$/i;

export type Part = [text: string, kind: string];

export interface Coloured {
  lua: boolean;
  /** The line in parts, each with what it is, for its colour. */
  parts: Part[];
}

/** A comment or text that goes on below the line. */
interface Open {
  close: string;
  kind: string;
}

const shapeOf = (comment: string, quoted: string, number: string) =>
  new RegExp(
    `(?<note>${comment})|(?<quoted>${quoted})|(?<section>\\[(?:ENABLE|DISABLE)\\]|\\{\\$\\w+\\})|(?<word>[A-Za-z_][\\w.]*)|${number}`,
    "gi",
  );
// What has no end on its line is taken to the end of it.
const ASM = shapeOf(
  String.raw`//.*$|/(?=\*).*?(?:\*/|$)|\{(?!\$)[^}]*(?:\}|$)`,
  `"[^"]*(?:"|$)|'[^']*(?:'|$)`,
  String.raw`\b0x[\da-f]+\b|[#$]?\b[\da-f]+\b`,
);
const LUA_SHAPE = shapeOf(
  String.raw`--\[(?<n>=*)\[.*?(?:\]\k<n>\]|$)|--.*$`,
  String.raw`"(?:\\.|[^"\\])*(?:"|$)|'(?:\\.|[^'\\])*(?:'|$)|\[(?<t>=*)\[.*?(?:\]\k<t>\]|$)`,
  String.raw`\b0x[\da-f]+\b|\b\d+(?:\.\d+)?\b`,
);

/** What ends this comment or text, if it can have several lines. */
function closeOf(text: string): string | null {
  if (text.startsWith("{")) return "}";
  if (text.startsWith("/*")) return "*/";
  const long = /^(?:--)?\[(=*)\[/.exec(text);
  return long ? `]${long[1]}]` : null;
}

/** `name(`, also of a library such as `string.format(`, but not that of an object. */
const isCall = (word: string, next: string | undefined) =>
  next === "(" && /^((string|table|math|os|io|debug|coroutine|utf8|bit32)\.)?\w+$/.test(word);

function partsOf(line: string, lua: boolean, above: Open | null): [Part[], Open | null] {
  const parts: Part[] = [];
  let at = 0;
  if (above) {
    const end = line.indexOf(above.close);
    if (end < 0) return [[[line, above.kind]], above];
    at = end + above.close.length;
    parts.push([line.slice(0, at), above.kind]);
  }
  let open: Open | null = null;
  /** The first word of a line of code is what it does. */
  let first = !lua;
  const shape = lua ? LUA_SHAPE : ASM;
  shape.lastIndex = at;
  for (const found of line.matchAll(shape)) {
    if (found.index > at) parts.push([line.slice(at, found.index), ""]);
    const text = found[0];
    const { note, quoted, section, word } = found.groups ?? {};
    at = found.index + text.length;
    let kind = "number";
    if (note) kind = "comment";
    else if (quoted) kind = "address";
    else if (section) kind = "section";
    else if (word) {
      if (lua) kind = LUA_WORDS.has(word) ? "mnemonic" : isCall(word, line[at]) ? "call" : "";
      else if (REGISTER.test(word)) kind = "register";
      else if (WORDS.has(word.toLowerCase())) kind = "command";
      else if (/^[0-9a-f]+$/i.test(word) && !first) kind = "number";
      else kind = first && line[at] !== ":" ? "mnemonic" : "";
    }
    if (!note) first = false;
    const close = note || quoted ? closeOf(text) : null;
    if (close && !text.includes(close)) open = { close, kind };
    parts.push([text, kind]);
  }
  if (at < line.length) parts.push([line.slice(at), ""]);
  return [parts, open];
}

/**
 * The lines with their colours. All are Lua in the script of the table. Else this follows `plain_lines` of the
 * engine in what is a comment and what is Lua.
 */
export function colour(lines: string[], all: boolean): Coloured[] {
  let lua = all;
  /** Whether the part above both sections ended in Lua: each section starts like that. */
  let headIsLua: boolean | null = null;
  let open: Open | null = null;
  return lines.map((line) => {
    let parts: Part[];
    const above = open;
    [parts, open] = partsOf(line, lua, above);
    if (all) return { lua, parts };
    const code = lua
      ? line
      : parts.map(([text, kind]) => (kind === "comment" ? "" : text)).join("");
    const mark = code.trim().toLowerCase();
    const isSection = mark === "[enable]" || mark === "[disable]";
    if (!isSection && mark !== "{$lua}" && mark !== "{$asm}") return { lua, parts };
    // In Lua a mark counts even within a comment or text.
    if (lua) [parts, open] = partsOf(line, false, null);
    if (isSection) {
      headIsLua ??= lua;
      lua = headIsLua;
    } else lua = mark === "{$lua}";
    return { lua: false, parts };
  });
}
