// Made from crates/protocol by `just types`. Do not edit.
import type { Address, ValueType } from "./protocol";
import type { CodeToken } from "./protocolCode";

/**
 * A text that the table keeps.
 */
export type TextOf = { "text": "script", id: number, } | { "text": "tableLua" } | { "text": "comments" };

/**
 * What to do about scripts. Each answers `Reply::Done`.
 */
export type ScriptDo = { "do": "setText", of: TextOf, to: string, } | { "do": "check", text: string, of: TextOf | null, } | { "do": "cancelCheck" } | { "do": "cancelTurning", id: number, } | { "do": "stopTimers", id: number, } | { "do": "answerQuestion", question: number, yes: boolean, } | { "do": "answerBox", question: number, button: number | null, text: string, } | { "do": "runLua", code: string, } | { "do": "stopLua" } | { "do": "clearConsole" } | { "do": "study", address: Address, 
/**
 * The script finds its place by the bytes there, which may survive an update of the
 * program, and not by the address.
 */
byBytes: boolean, } | { "do": "cancelStudy" };

/**
 * How the look for mistakes in a script goes.
 */
export type CheckView = { 
/**
 * The text that was checked.
 */
text: string, 
/**
 * From 0 to 1 while it runs.
 */
progress: number | null, 
/**
 * What it found to be right.
 */
good: string | null, problem: string | null, 
/**
 * The line of the problem, from 1.
 */
line: number | null, };

export type ConsoleView = { lines: Array<ConsoleLine>, running: boolean, };

export type ConsoleLine = { kind: ConsoleKind, text: string, };

export type ConsoleKind = "typed" | "printed" | "returned" | "error";

/**
 * A script that changes code, written by Scry.
 */
export type StudyView = { address: Address, 
/**
 * None while it searches.
 */
script: WrittenScript | null, 
/**
 * Why no safe script can be written.
 */
problem: string | null, };

export type WrittenScript = { place: string, 
/**
 * The symbol that the script gives to the place.
 */
name: string, text: string, 
/**
 * What the user should know before turning it on.
 */
warnings: Array<string>, };

/**
 * Lua that wants to change the program: all the code that will run.
 */
export type QuestionView = { id: number, 
/**
 * The script, by its description.
 */
name: string, 
/**
 * It is on already, and one of its timers got to code that was not shown before.
 */
timer: boolean, 
/**
 * What in it changes the program or the table.
 */
writes: Array<string>, parts: Array<CodePart>, };

export type CodePart = { 
/**
 * What it is for, in words.
 */
title: string, code: string, };

/**
 * A message or question that a script shows.
 */
export type BoxView = { id: number, 
/**
 * The script, or the console.
 */
from: string, caption: string, text: string, warning: boolean, 
/**
 * What the box to type in starts with. None: only buttons.
 */
input: string | null, 
/**
 * The main one first.
 */
buttons: Array<BoxButton>, };

export type BoxButton = { label: string, result: number, };

/**
 * What to do with the ways. Each answers `Reply::Done`, and works in the background.
 */
export type PointerDo = { "do": "find", 
/**
 * The entry it is for: what is added has its name and type. Else `address` and `kind`.
 */
entry: number | null, address: Address | null, kind: ValueType, settings: PointerSettings, } | { "do": "cancel" } | { "do": "compare", aim: PointerAim, } | { "do": "undo" } | { "do": "save", path: string, } | { "do": "open", path: string, } | { "do": "forget" } | { "do": "list", wish: PointerWish, } | { "do": "add", rows: Array<number>, };

export type PointerSettings = { 
/**
 * The most offsets on the way, 1 to 10.
 */
depth: number, 
/**
 * The largest offset, in hexadecimal, up to FFFFF.
 */
reach: string, starts: PointerStarts, 
/**
 * What every way has to end with, in hexadecimal, if that is known. The last one is next to
 * the value.
 */
ends: Array<string>, };

/**
 * The modules that a way may start in.
 */
export type PointerStarts = { "in": "any" } | { "in": "notWindows" } | { "in": "only", names: Array<string>, };

export type PointerAim = { "to": "address", address: string, } | { "to": "value", value: string, } | { "to": "row", row: number, };

export type PointerWish = { module: string | null, 
/**
 * How many offsets.
 */
length: number | null, 
/**
 * These follow each other somewhere on the way, in hexadecimal.
 */
offsets: Array<string>, 
/**
 * What they lead to now.
 */
value: string | null, sort: PointerSort | null, descending: boolean, };

export type PointerSort = { "by": "base" } | { "by": "offset", number: number, } | { "by": "address" } | { "by": "value" };

export type PointersView = { 
/**
 * What the value is called. Empty before the first search.
 */
name: string, 
/**
 * Ways that there are, and those that the wish lists.
 */
total: number, count: number, 
/**
 * How many there were before the last comparison.
 */
before: number | null, 
/**
 * From 0 to 1 while it searches or compares.
 */
progress: number | null, comparing: boolean, canUndo: boolean, 
/**
 * The list is being sorted or filtered.
 */
arranging: boolean, 
/**
 * What the search left out, in words.
 */
cut: string | null, 
/**
 * The longest way.
 */
depth: number, 
/**
 * Those that the ways start in.
 */
modules: Array<string>, rows: Array<PointerRow>, };

export type PointerRow = { 
/**
 * `module+offset`.
 */
base: string, 
/**
 * In hexadecimal, the one that is followed first in front.
 */
offsets: Array<string>, 
/**
 * Where it leads now.
 */
address: Address | null, value: string | null, };

/**
 * Changes to what is known. Each is one step of the table's history, and answers `Reply::Done`.
 */
export type ObjectDo = { "do": "addType", name: string, } | { "do": "renameType", id: number, name: string, } | { "do": "removeType", id: number, } | { "do": "editField", of: string, field: number | null, change: FieldEdit, 
/**
 * A global that gets this type in the same step.
 */
global: number | null, } | { "do": "removeField", id: number, } | { "do": "editGlobal", id: number | null, change: GlobalEdit, } | { "do": "removeGlobal", id: number, } | { "do": "addPlace", 
/**
 * Such as `[game.exe+10]+8`.
 */
way: string, name: string, 
/**
 * One of `FIELD_TYPES`, or any that the table has.
 */
kind: string, 
/**
 * In bytes, for text and bytes.
 */
size: number, } | { "do": "suggest" };

export type FieldEdit = { 
/**
 * In hexadecimal.
 */
offset: string, name: string, 
/**
 * One of `FIELD_TYPES`, or any that the table has.
 */
kind: string, 
/**
 * In bytes.
 */
size: number, 
/**
 * The type at the other end of a pointer. Empty for a new one without a name.
 */
pointsTo: string | null, };

export type GlobalEdit = { name: string, 
/**
 * Where it is: for a pointer, where the pointer is.
 */
address: string, 
/**
 * The type of the object there, by name. Without one it is a plain value of `kind`.
 */
typeName: string | null, 
/**
 * The object is not there, but where the pointer there leads.
 */
pointer: boolean, kind: string, note: string, };

export type KnownView = { types: Array<TypeRow>, globals: Array<GlobalRow>, 
/**
 * What a field can be.
 */
kinds: Array<FieldKind>, };

export type FieldKind = { name: string, size: number, };

export type TypeRow = { id: number, name: string, 
/**
 * It has the name it got by itself.
 */
unnamed: boolean, fields: number, 
/**
 * The way to one of them that the table knows, such as `[game.exe+10]`.
 */
way: string | null, };

export type GlobalRow = { id: number, name: string, 
/**
 * Where it is, for `GlobalEdit::address`.
 */
address: string, 
/**
 * The way to the object or value.
 */
way: string, 
/**
 * The type of the object. None for a plain value.
 */
typeName: string | null, pointer: boolean, 
/**
 * Of a plain value.
 */
kind: string, value: string | null, note: string, };

/**
 * A fixed pointer that the program's code uses.
 */
export type SuggestedRow = { way: string, place: string, uses: number, };

export type SuggestedView = { running: boolean, rows: Array<SuggestedRow>, };

/**
 * An object, beside others of its kind.
 */
export type ObjectView = { 
/**
 * The type, if the table has it.
 */
typeId: number | null, 
/**
 * Bytes that are looked at.
 */
size: number, 
/**
 * The object itself, then the others that were asked for.
 */
columns: Array<ObjectColumn>, lines: Array<ObjectLine>, };

export type ObjectColumn = { way: string, address: Address | null, 
/**
 * Why it cannot be shown.
 */
problem: string | null, };

export type ObjectLine = { 
/**
 * From the start of the object, in bytes.
 */
offset: number, 
/**
 * The field, if the table knows it. Else the type is a guess from what is there.
 */
field: number | null, name: string, kind: string, size: number, 
/**
 * The type that it points to, or that lies there.
 */
typeName: string | null, 
/**
 * It holds a pointer to a place that there is: where that is in the first column.
 */
leads: Address | null, 
/**
 * What is there in each column. None if it cannot be read.
 */
values: Array<string | null>, };

/**
 * Which objects to read, from one of them on.
 */
export type Follow = { 
/**
 * The first object. Empty to see only what its type has.
 */
way: string, typeName: string, 
/**
 * How many steps away from it are read by themselves.
 */
levels: number, 
/**
 * Fields, by the way to them, that are followed or not whatever `levels` says.
 */
turned: { [key in string]: boolean }, 
/**
 * An object that several fields lead to comes once. Else once for each of them.
 */
once: boolean, };

/**
 * One object of several, with the fields of its type.
 */
export type ObjectNode = { way: string, typeName: string, address: Address | null, 
/**
 * Why it cannot be shown.
 */
problem: string | null, 
/**
 * Steps away from the first one.
 */
level: number, lines: Array<WayLine>, };

export type WayLine = { 
/**
 * Its `values` has one.
 */
line: ObjectLine, 
/**
 * The way to the place.
 */
way: string, 
/**
 * There is an object with fields at the other end, or in it.
 */
leads: boolean, 
/**
 * That object, by its number in the list, if it was followed.
 */
to: number | null, };

/**
 * Looks for a value through the pointers of an object.
 */
export type FindValue = { 
/**
 * The object.
 */
way: string, kind: ValueType, value: string, 
/**
 * How many pointers away it may be. Up to 5.
 */
levels: number, 
/**
 * Looks only at these paths, found before.
 */
within: Array<Array<number>> | null, };

export type ValuePath = { offsets: Array<number>, 
/**
 * Such as `+10 → +8`.
 */
text: string, 
/**
 * The whole way, for an entry of the table.
 */
way: string, value: string | null, };

/**
 * A function with a name: a line of code with a text above it, see `Request::SetComment`.
 */
export type FunctionRow = { id: number, 
/**
 * Without what it returns and takes.
 */
name: string, 
/**
 * The first line of the text above it.
 */
signature: string, 
/**
 * The lines after that.
 */
note: string, 
/**
 * As the table keeps it.
 */
place: string, 
/**
 * Where it is now.
 */
address: Address | null, 
/**
 * The types of the table that the signature names.
 */
types: Array<string>, };

/**
 * What a function calls, and what calls it.
 */
export type ConnectionsView = { 
/**
 * No function starts at the address: this is probably the one that is meant.
 */
start: Address | null, 
/**
 * From 0 to 1 while the callers are searched for.
 */
progress: number | null, callers: Array<ConnectionRow>, calls: Array<ConnectionRow>, 
/**
 * Code that takes the address, maybe to call it later.
 */
takers: Array<ConnectionRow>, };

export type ConnectionRow = { 
/**
 * Of the function, or of the line when that is all that is known.
 */
address: Address, place: string, 
/**
 * Of the table, or of the module.
 */
name: string | null, 
/**
 * The function of the table, if it is one.
 */
function: number | null, 
/**
 * The lines that call.
 */
lines: Array<Address>, };

/**
 * A class, by what stays the same when all is read again.
 */
export type ClassName = { 
/**
 * The file it is from.
 */
file: string, 
/**
 * With its namespace.
 */
name: string, 
/**
 * How many other types it is made for.
 */
generics: number, };

export type ClassDo = { "do": "read" } | { "do": "addEntry", class: ClassName, field: string, } | { "do": "addType", class: ClassName, } | { "do": "attachCollector", accepted: boolean, } | { "do": "detachCollector" } | { "do": "compile", class: ClassName, method: number, };

export type ClassesView = { 
/**
 * What the program is made with, such as `Unity Mono`. Empty if it has no such classes.
 */
title: string, reading: boolean, problem: string | null, 
/**
 * Whether there is a collector for it, to compile methods with.
 */
compiles: boolean, collector: boolean, 
/**
 * Whether the user has accepted what the collector risks.
 */
accepted: boolean, 
/**
 * Classes that there are.
 */
total: number, 
/**
 * Those that fit, and the first of them.
 */
count: number, rows: Array<ClassHit>, };

export type ClassHit = { class: ClassName, 
/**
 * `Class`, `Struct`, `Enum`, `Interface` or `Delegate`.
 */
kind: string, 
/**
 * The field or method that was found, if it is not the class itself.
 */
member: string | null, 
/**
 * The text in the code of that method.
 */
text: string | null, };

export type ClassView = { class: ClassName, 
/**
 * What `ClassDo::AddType` calls the type that it makes.
 */
typeName: string, kind: string, 
/**
 * What it is made from, the closest first.
 */
parents: Array<ClassRef>, interfaces: Array<ClassRef>, 
/**
 * Classes made from it.
 */
children: Array<ClassRef>, fields: Array<ClassField>, properties: Array<ClassProperty>, methods: Array<ClassMethod>, };

export type ClassRef = { text: string, 
/**
 * None if it was not read.
 */
class: ClassName | null, };

export type ClassField = { name: string, kind: ClassRef, 
/**
 * The class that has it: this one, or one of its parents.
 */
of: string, owner: ClassName, 
/**
 * From the start of each object, in hexadecimal.
 */
offset: string | null, 
/**
 * There is one for all: where it is, and how to write that in an entry.
 */
address: Address | null, way: string | null, value: string | null, 
/**
 * Why it has no place, or that it is a constant.
 */
note: string | null, };

export type ClassProperty = { name: string, kind: string, 
/**
 * `get`, `set` or both.
 */
access: string, 
/**
 * What its code names.
 */
uses: Array<ClassUse>, };

export type ClassMethod = { 
/**
 * Its number in the file.
 */
id: number, name: string, signature: string, 
/**
 * Where its code is, once it was compiled.
 */
address: Address | null, 
/**
 * Why it cannot be compiled.
 */
noCode: string | null, 
/**
 * What its code names.
 */
uses: Array<ClassUse>, };

/**
 * Something that the code of a method names, or code that names a member.
 */
export type ClassUse = { 
/**
 * `calls`, `reads`, `writes`, `makes` or `text`.
 */
how: string, text: string, class: ClassName | null, };

export type TraceDo = { "do": "start", wish: TraceWish, } | { "do": "stop" };

/**
 * As the user typed it.
 */
export type TraceWish = { from: Address, 
/**
 * Instructions, and seconds, at most.
 */
most: string, seconds: string, 
/**
 * Also what is called.
 */
intoCalls: boolean, 
/**
 * Also code of Windows.
 */
intoWindows: boolean, 
/**
 * Only code of the module that it starts in.
 */
stays: boolean, 
/**
 * Conditions as for a breakpoint, or empty.
 */
startIf: string, untilIf: string, 
/**
 * An address to end at, or empty.
 */
until: string, };

export type TraceView = { 
/**
 * Another number for each trace. None before the first.
 */
id: number | null, 
/**
 * Nothing got to the address yet.
 */
waiting: boolean, running: boolean, 
/**
 * How it stands, in words.
 */
state: string, 
/**
 * Lines that were recorded, and how many of them show.
 */
total: number, count: number, rows: Array<TraceRow>, };

export type TraceRow = { line: number, 
/**
 * Calls that it is inside of.
 */
depth: number, 
/**
 * It calls something that was recorded, and whether that shows.
 */
call: boolean, open: boolean, address: Address, place: string, text: string, tokens: Array<CodeToken>, 
/**
 * What it did with memory, in words.
 */
used: string | null, usedAt: Address | null, };

export type OptionDo = { "set": "lua", rule: LuaRule, } | { "set": "debugger", inside: boolean, } | { "set": "hotkeys", on: boolean, } | { "set": "sounds", on: boolean, } | { "set": "gameKey", id: string, keys: Array<number>, } | { "set": "ai", on: boolean, level: AiLevel, };

export type LuaRule = "always" | "new" | "ask" | "never";

export type AiLevel = "look" | "table" | "game";

export type OptionsView = { lua: LuaRule, inside: boolean, 
/**
 * The program hides threads from Windows' debugger.
 */
hides: boolean, hotkeys: boolean, sounds: boolean, gameKeys: Array<GameKeyRow>, 
/**
 * Every key that can be used.
 */
keys: Array<KeyName>, ai: AiView, };

export type GameKeyRow = { id: string, title: string, keys: Array<number>, 
/**
 * Such as `Ctrl+F1`. Empty for none.
 */
names: string, };

export type KeyName = { key: number, name: string, };

export type AiView = { on: boolean, 
/**
 * It is ready. Else it could not start.
 */
open: boolean, level: AiLevel, 
/**
 * Adds Scry to Claude Code. It has a key in it that must not be shared.
 */
command: string | null, 
/**
 * Seconds since it last asked for something. None when it did not lately.
 */
seen: number | null, 
/**
 * What it did, the latest first.
 */
deeds: Array<DeedRow>, };

export type DeedRow = { text: string, 
/**
 * Why it was not done.
 */
problem: string | null, count: number, 
/**
 * Seconds since.
 */
age: number, };

/**
 * A key of an entry of the table.
 */
export type HotkeyRow = { 
/**
 * Which of the entry's keys it was, from 0. None for a new one.
 */
from: number | null, 
/**
 * One of `EntryKeys::actions`, or another that the file has.
 */
action: string, keys: Array<number>, 
/**
 * The same as text. Not read when it is sent.
 */
names: string, 
/**
 * What to set, add or subtract.
 */
value: string, };

/**
 * The keys of an entry, and what one can choose from.
 */
export type EntryKeys = { hotkeys: Array<HotkeyRow>, actions: Array<HotkeyAction>, keys: Array<KeyName>, };

export type HotkeyAction = { id: string, title: string, 
/**
 * It needs a value.
 */
value: boolean, };

/**
 * A value that an entry can be set to by name.
 */
export type NamedValue = { value: string, label: string, };

/**
 * Unsaved changes of a Scry that ended without warning.
 */
export type RecoveryRow = { 
/**
 * For `Request::Recover`.
 */
name: string, 
/**
 * The table's file. None for a new table.
 */
path: string | null, 
/**
 * Seconds since they were written, in minutes.
 */
age: number, 
/**
 * How many more there are.
 */
more: number, };

/**
 * How fast the program's clock goes.
 */
export type SpeedView = { 
/**
 * 1 is normal.
 */
speed: number, 
/**
 * It has asked for the time since, so it can have had an effect.
 */
noticed: boolean, };

/**
 * Code that is not as its file has it.
 */
export type ChangedView = { module: string | null, running: boolean, problem: string | null, rows: Array<ChangedRow>, };

export type ChangedRow = { address: Address, place: string, 
/**
 * In hexadecimal.
 */
original: string, now: string, 
/**
 * Who changed it, if that is known.
 */
by: string | null, };
