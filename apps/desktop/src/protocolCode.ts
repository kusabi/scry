// Made from crates/protocol by `just types`. Do not edit.
import type { Address } from "./protocol";

export type CodeLine = { address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * Hexadecimal, two digits for each byte.
 */
bytes: string, text: string, 
/**
 * The same text in its parts.
 */
tokens: Array<CodeToken>, 
/**
 * The function it is in, as far as that is known. Only in a listing.
 */
function: FunctionRef | null, 
/**
 * Where it jumps or calls to. Only in a listing.
 */
target: TargetRef | null, 
/**
 * The comment beside the line, from the table. Only in a listing.
 */
comment: string | null, 
/**
 * The text above the line, from the table. Only in a listing.
 */
header: string | null, };

/**
 * A part of an instruction.
 */
export type CodeToken = { kind: TokenKind, text: string, 
/**
 * What the address that it is has for a name.
 */
name: string | null, };

export type TokenKind = "mnemonic" | "register" | "number" | "address" | "keyword" | "plain";

/**
 * Code that was changed.
 */
export type PatchRow = { id: number, address: Address, 
/**
 * Hexadecimal, what `Restore` puts back.
 */
original: string, 
/**
 * Hexadecimal, what is there now.
 */
bytes: string, 
/**
 * The instructions that were replaced.
 */
before: string, 
/**
 * Those that replaced them.
 */
after: string, };

/**
 * A function, by its names.
 */
export type FunctionRef = { start: Address, 
/**
 * `module.Function`, if it has a name.
 */
name: string | null, 
/**
 * `module+offset`, if it is in a module.
 */
place: string | null, 
/**
 * Whether the start is a guess, and not from the unwind tables.
 */
guessed: boolean, };

export type TargetRef = { address: Address, 
/**
 * Read from a place in memory, as calls to imported functions do.
 */
through: boolean, name: string | null, place: string | null, 
/**
 * The first line of what the table says of it.
 */
note: string | null, };

/**
 * What a typed instruction comes to, before it is written. For `Patch`.
 */
export type Replacement = { 
/**
 * Hexadecimal, what is there now.
 */
expected: string, 
/**
 * Hexadecimal, what would be there, `nop`s to fill up included.
 */
bytes: string, 
/**
 * How many of them.
 */
nops: number, 
/**
 * The new instructions.
 */
lines: Array<CodeLine>, 
/**
 * Instructions after the first that would be lost too.
 */
overwritten: Array<CodeLine>, };

/**
 * The registers of the thread that is shown while the program is stopped.
 */
export type RegistersView = { thread: number, 
/**
 * `rax` to `r15`, then `rip`.
 */
general: Array<RegisterRow>, 
/**
 * The whole register, and its bits.
 */
flags: RegisterRow, bits: Array<FlagRow>, 
/**
 * `st0` to `st7`.
 */
x87: Array<RegisterRow>, 
/**
 * `xmm0` to `xmm15`.
 */
vector: Array<RegisterRow>, 
/**
 * The control, status and tag words of the x87, and `mxcsr`.
 */
control: Array<RegisterRow>, };

/**
 * One register, in hexadecimal and read as numbers.
 */
export type RegisterRow = { 
/**
 * `rax`, `st0`, `xmm3`, `mxcsr`: what `SetRegister` takes.
 */
name: string, 
/**
 * All digits of it, 16 for a general register, 20 for `st0`, 32 for `xmm0`.
 */
hex: string, 
/**
 * Read as single-precision numbers, lowest first. Only for vector registers.
 */
singles: Array<string>, 
/**
 * Read as double-precision numbers. For `st0` to `st7` it is the one value.
 */
doubles: Array<string>, 
/**
 * What the value looks like. Only for general registers.
 */
hint: ValueHint | null, };

/**
 * A bit of the flags register.
 */
export type FlagRow = { 
/**
 * `zf`: what `SetRegister` takes, with 0 or 1.
 */
name: string, set: boolean, 
/**
 * Whether it may be changed.
 */
editable: boolean, };

/**
 * A call that led to where the program stands.
 */
export type FrameRow = { 
/**
 * Where it stands: for the first row the next instruction, for the others where the call
 * returns to.
 */
address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * `module.Function+offset`, if it has a name.
 */
name: string | null, 
/**
 * The stack pointer in that frame. For a guess, where the return address was found.
 */
sp: Address, 
/**
 * Whether it was worked out from the unwind tables. If not, it is a guess: an address on
 * the stack that follows a call, which may be left over from earlier calls.
 */
exact: boolean, };

/**
 * What a value looks like, going by the memory of the target.
 */
export type ValueHint = { kind: HintKind, 
/**
 * `called by game.exe+1A2B`, `game.exe+1A2B`, `→ (float) 1.5`, `stack +28`, `(4 bytes) 10`.
 */
text: string, 
/**
 * The place in a module that it names, to show.
 */
address: Address | null, };

export type HintKind = "call" | "module" | "pointer" | "stack" | "number";

/**
 * Eight bytes of the stack.
 */
export type StackWord = { 
/**
 * From the stack pointer, in bytes.
 */
offset: number, 
/**
 * 16 hexadecimal digits.
 */
value: string, hint: ValueHint | null, };

/**
 * What an instruction found by a watch worked with, the latest time it ran.
 */
export type TouchView = { 
/**
 * The general registers as the thread had them right after the instruction. The floating-point
 * ones are not kept, so those rows are empty.
 */
registers: RegistersView, 
/**
 * The calls that led there, worked out from a copy of the top of the stack. At most 256. It
 * is empty if the copy could not be taken.
 */
frames: Array<FrameRow>, 
/**
 * The top of the stack from that copy, as far as it was taken. At most 256.
 */
words: Array<StackWord>, 
/**
 * What the instruction read or wrote, worked out from the registers.
 */
operands: Array<OperandRow>, };

/**
 * A place in memory that an instruction reads or writes.
 */
export type OperandRow = { address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * In bytes.
 */
size: number, read: boolean, written: boolean, 
/**
 * Hexadecimal, what is there now. None if it cannot be read, or is more than 8 bytes.
 */
value: string | null, };

/**
 * A place in memory that an instruction met while it was collected, see `Request::Reached`.
 */
export type ReachedRow = { address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * In bytes.
 */
size: number, read: boolean, written: boolean, 
/**
 * Hexadecimal, what is there now. None if it cannot be read, or is more than 8 bytes.
 */
value: string | null, 
/**
 * How often it was met. Too low when the watch is `limited`.
 */
count: number, };

/**
 * What `Request::Collect` has found so far.
 */
export type Collected = { 
/**
 * How many different places were met.
 */
count: number, 
/**
 * How many it keeps. Beyond that, new places are not kept, see `full`.
 */
most: number, 
/**
 * Whether a place was met that did not fit: the list is not all of them.
 */
full: boolean, };

export type CodeSearchState = { 
/**
 * Another number for each search.
 */
id: number, 
/**
 * What it looks for, in words.
 */
what: string, count: number, 
/**
 * From 0 to 1 while it runs.
 */
progress: number | null, 
/**
 * Why it did not finish.
 */
error: string | null, 
/**
 * What this kind of search cannot find. Clients show it with the results.
 */
cannot: string, 
/**
 * More was found than is kept: these are the first of them.
 */
cut: boolean, };

/**
 * An instruction that a search of the code found.
 */
export type CodeHit = { 
/**
 * The instruction, with the function it is in.
 */
line: CodeLine, 
/**
 * For a search by text: the text that the instruction refers to.
 */
text: FoundText | null, };

export type FoundText = { 
/**
 * Where the text is.
 */
address: Address, 
/**
 * As far as it goes, cut at 120 characters.
 */
text: string, 
/**
 * UTF-16, and not UTF-8.
 */
wide: boolean, };
