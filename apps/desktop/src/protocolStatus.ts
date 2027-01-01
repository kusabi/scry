// Made from crates/protocol by `just types`. Do not edit.
import type { BoxView, QuestionView, RecoveryRow, SpeedView } from "./protocolTools";
import type { Access, Address, BreakKind, Notation, Style, ValueType } from "./protocol";
import type { CodeLine, CodeSearchState, Collected, PatchRow } from "./protocolCode";

export type Status = { process: ProcessState | null, 
/**
 * None while no debugger is attached.
 */
debugger: DebuggerState | null, scan: ScanState | null, 
/**
 * The results that were asked for.
 */
rows: Array<HitRow>, 
/**
 * From 0 to 1 while a scan runs.
 */
progress: number | null, 
/**
 * Why the last scan did not finish. Gone with the next one.
 */
scanError: string | null, table: TableState, 
/**
 * The entries of the table, groups apart, in the order they are shown in.
 */
entries: Array<EntryRow>, groups: Array<GroupRow>, 
/**
 * The numbers of the entries and groups as they are shown: each group is followed by what
 * is in it, whether it is open or not.
 */
order: Array<number>, watches: Array<WatchRow>, 
/**
 * How many writes can be undone.
 */
undoable: number, patches: Array<PatchRow>, 
/**
 * The scripts that are on, by name, in the order they were turned on.
 */
scriptsOn: Array<string>, breakpoints: Array<BreakpointRow>, 
/**
 * Of the four places of the processor that watches and breakpoints share.
 */
slotsUsed: number, 
/**
 * Threads of the program that hide from debuggers, and so get no breakpoints or watches.
 */
hiddenThreads: number, 
/**
 * Set while the program is stopped.
 */
paused: PausedRow | null, 
/**
 * The search of the code that runs or has results, see `Request::FindCode`.
 */
codeSearch: CodeSearchState | null, 
/**
 * The latest things to tell the user, the last one newest. All of them are in `Request::Messages`.
 */
messages: Array<MessageRow>, speed: SpeedView, 
/**
 * The Lua of a script wants to change the program: it waits for an answer.
 */
question: QuestionView | null, 
/**
 * A script shows a message or asks for something, and waits.
 */
luaBox: BoxView | null, 
/**
 * Unsaved changes of a Scry that ended without warning.
 */
recovery: RecoveryRow | null, 
/**
 * An AI uses Scry: how far it may go, in words.
 */
ai: string | null, 
/**
 * What the program is made with, if its classes can be read.
 */
framework: string | null, };

export type ProcessState = { pid: number, name: string, running: boolean, };

export type DebuggerState = "attached" | "leaving" | "paused" | "stepping";

export type ScanState = { 
/**
 * Another number whenever the results are other ones.
 */
id: number, kind: ValueType, notation: Notation, 
/**
 * Absent from an engine from before it, which means all off.
 */
style: Style, count: number, canUndo: boolean, 
/**
 * Whether `SaveScan` kept results to compare with.
 */
saved: boolean, };

/**
 * The file of the table.
 */
export type TableState = { 
/**
 * None while it was not saved or opened.
 */
path: string | null, unsaved: boolean, 
/**
 * Whether there is a change for `Request::UndoTable` to take back.
 */
canUndo: boolean, canRedo: boolean, 
/**
 * Files opened or saved lately, the last one first.
 */
recent: Array<string>, 
/**
 * Tables about the program that was attached to, the likeliest first: recent ones, and
 * others near them. Empty while one of them, or a table for the program, is in use.
 */
offers: Array<string>, };

export type HitRow = { address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * What is there now. None if it cannot be read.
 */
value: string | null, 
/**
 * What the scan found.
 */
previous: string, 
/**
 * What the first scan found. None if it did not find this place.
 */
first: string | null, };

/**
 * A program or library loaded into the process.
 */
export type ModuleRow = { 
/**
 * File name, like `game.exe`.
 */
name: string, base: Address, size: number, 
/**
 * Where its code starts, or the module itself if it has none.
 */
code: Address, };

/**
 * The memory around an address: the pages from its own on that are alike.
 */
export type RegionRow = { 
/**
 * Like `Execute/Read`, `Read/Write` or `Free`.
 */
protection: string, 
/**
 * Where what was allocated as one starts.
 */
allocationBase: Address, base: Address, size: number, 
/**
 * File name of the module it is in.
 */
module: string | null, };

export type EntryRow = { id: number, 
/**
 * The entry or group it is in. None at the top of the table.
 */
parent: number | null, 
/**
 * How many entries and groups it is inside of.
 */
depth: number, description: string, 
/**
 * What the entry keeps: `module+offset`, a plain address, `+offset` from the entry it is in, or a whole
 * pointer path.
 */
place: string, 
/**
 * Where the path starts: `module+offset`, a plain address or `+offset`.
 */
base: string, 
/**
 * Offsets of the pointer path, in hexadecimal. The first is followed first.
 */
offsets: Array<string>, 
/**
 * Where the path leads, step by step: the base, then after each offset. Ends early where
 * the path breaks.
 */
steps: Array<Address>, 
/**
 * Where the value is now. None while its module is not loaded or its path is broken.
 */
address: Address | null, kind: ValueType, notation: Notation, style: Style, 
/**
 * In bytes.
 */
length: number, value: string | null, frozen: boolean, 
/**
 * Entries in it, at any depth.
 */
count: number, 
/**
 * Whether what is in it shows only while it is frozen.
 */
hideWhenOff: boolean, 
/**
 * `RRGGBB`, if it has a colour of its own.
 */
color: string | null, 
/**
 * What the value is called in the entry's list of choices.
 */
label: string | null, 
/**
 * It has such a list, see `Request::Choices`.
 */
choices: boolean, 
/**
 * Its keys, such as `Ctrl+F1`.
 */
hotkeys: Array<string>, };

/**
 * A group of the table. It shares its numbers with the entries.
 */
export type GroupRow = { id: number, parent: number | null, depth: number, description: string, 
/**
 * Whether what is in it shows only while `state` is not off.
 */
hideWhenOff: boolean, 
/**
 * Whether turning it on or off does the same to its entries.
 */
togglesEntries: boolean, 
/**
 * Whether a value typed for it goes to all of its entries.
 */
passesValues: boolean, 
/**
 * Whether it is on. Of its entries if it has some and `toggles_entries` is set, else its own. One that hides what is
 * in it has its own too while nothing in it is frozen.
 */
state: GroupState, 
/**
 * Entries in it, those in groups in it too.
 */
count: number, 
/**
 * It is a script, see `Request::Script`.
 */
script: boolean, 
/**
 * From 0 to 1 while it is being turned on or off.
 */
turning: number | null, 
/**
 * Its Lua goes on by itself, at this interval in milliseconds.
 */
timer: number | null, color: string | null, hotkeys: Array<string>, 
/**
 * Set for a type of value that Scry does not know: its name. It is saved as it was.
 */
note: string | null, };

export type GroupState = "off" | "some" | "on";

/**
 * An entry that a change to several could not make.
 */
export type Failure = { id: number, reason: string, };

export type WatchRow = { id: number, address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, size: number, access: Access, active: boolean, 
/**
 * It ended by itself, as the program got too slow.
 */
limited: boolean, found: Array<TouchRow>, 
/**
 * Only for `Request::Collect`: how many places it met. The rows are in `Request::Reached`.
 */
collected: Collected | null, };

export type BreakpointRow = { id: number, address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, size: number, kind: BreakKind, enabled: boolean, 
/**
 * Times it stopped the program.
 */
hits: number, 
/**
 * It only stops the program when this holds.
 */
condition: string | null, 
/**
 * Made by a changed byte in the code, and so without limit. Else it takes one of the four
 * places of the processor.
 */
software: boolean, };

/**
 * Where the program stands while it is stopped.
 */
export type PausedRow = { 
/**
 * The thread that is shown. After `Pause` it is the first one of the program.
 */
thread: number, 
/**
 * Where that thread stands. At a breakpoint of code it is that address, at one of data
 * the instruction *after* the one that touched it.
 */
address: Address, 
/**
 * `module+offset`, if the address is in a module.
 */
location: string | null, 
/**
 * The breakpoint that stopped it. None after `Pause`.
 */
breakpoint: number | null, };

/**
 * An instruction that touched a watched place.
 */
export type TouchRow = { 
/**
 * None if it cannot be read any more.
 */
instruction: CodeLine | null, 
/**
 * Where the instruction is: what `Request::Touch` takes.
 */
next: Address, 
/**
 * `module+offset` of `next`, if it is in a module.
 */
nextLocation: string | null, count: number, };

/**
 * Something that the user is told.
 */
export type MessageRow = { 
/**
 * Goes up with each.
 */
id: number, text: string, error: boolean, 
/**
 * It is about what the user just did, and not about what goes on by itself.
 */
asked: boolean, 
/**
 * Seconds since it was said.
 */
age: number, };
