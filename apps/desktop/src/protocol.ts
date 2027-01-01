// Made from crates/protocol by `just types`. Do not edit.
import type { ChangedView, CheckView, ClassDo, ClassName, ClassUse, ClassView, ClassesView, ConnectionsView, ConsoleView, EntryKeys, FindValue, Follow, FunctionRow, HotkeyRow, KnownView, NamedValue, ObjectDo, ObjectNode, ObjectView, OptionDo, OptionsView, PointerDo, PointersView, ScriptDo, StudyView, SuggestedView, TextOf, TraceDo, TraceView, ValuePath } from "./protocolTools";
import type { Failure, HitRow, MessageRow, ModuleRow, RegionRow, Status } from "./protocolStatus";
import type { CodeHit, CodeLine, FrameRow, ReachedRow, RegistersView, Replacement, StackWord, TouchView } from "./protocolCode";
export * from "./protocolStatus";
export * from "./protocolCode";
export * from "./protocolTools";

export type Request = { "type": "processes" } | { "type": "attach", pid: number, } | { "type": "detach", keepPatches: boolean, } | { "type": "messages" } | { "type": "status", rows: Rows | null, } | { "type": "scan", kind: ValueType, test: Test, scope: Scope, 
/**
 * How values are typed and shown in the results. A next scan keeps that of the first.
 */
notation?: Notation, 
/**
 * Byte order of numbers, and encoding and case of text. A next scan keeps that of the
 * first, and an entry added from the results keeps it too.
 */
style?: Style, 
/**
 * What a test that compares looks at. Only in a next scan.
 */
compare?: Compare, } | { "type": "cancelScan" } | { "type": "undoScan" } | { "type": "saveScan" } | { "type": "newScan" } | { "type": "results" } & Rows | { "type": "addResults", addresses: Array<Address>, } | { "type": "writeResults", addresses: Array<Address>, value: string, } | { "type": "removeResults", addresses: Array<Address>, } | { "type": "addAddress", address: string, kind: ValueType, } | { "type": "followPath", 
/**
 * The entry it is for, if any: a `+offset` base starts from what that one is in.
 */
id: number | null, base: string, offsets: Array<string>, kind: ValueType, notation: Notation, style?: Style, 
/**
 * In bytes, for text and bytes.
 */
length: number, } | { "type": "editEntry", id: number, edit: Edit, } | { "type": "editEntries", ids: Array<number>, edits: Array<Edit>, } | { "type": "setValues", ids: Array<number>, value: string, } | { "type": "setFrozen", id: number, frozen: boolean, } | { "type": "removeEntries", ids: Array<number>, } | { "type": "addGroup", parent: number | null, before: number | null, 
/**
 * Entries and groups to move into it, as part of the same step.
 */
ids?: Array<number>, } | { "type": "moveEntries", ids: Array<number>, parent: number | null, before: number | null, } | { "type": "editGroup", id: number, edit: GroupEdit, } | { "type": "undoTable" } | { "type": "redoTable" } | { "type": "addAddresses", addresses: Array<Address>, kind: ValueType, } | { "type": "copyEntries", ids: Array<number>, } | { "type": "pasteEntries", text: string, parent: number | null, before: number | null, } | { "type": "newTable", discard: boolean, } | { "type": "openTable", path: string, discard: boolean, } | { "type": "saveTable", path: string | null, overwrite: boolean, } | { "type": "watch", address: Address, 
/**
 * In bytes.
 */
size: number, access: Access, } | { "type": "collect", address: Address, } | { "type": "reached", watch: number, rows: Rows, } | { "type": "stopWatch", id: number, } | { "type": "resumeWatch", id: number, } | { "type": "touch", watch: number, next: Address, } | { "type": "removeWatch", id: number, } | { "type": "addBreakpoint", address: Address, 
/**
 * In bytes. Ignored for code.
 */
size: number, kind: BreakKind, 
/**
 * It only stops the program when this holds, such as `rcx == [game.exe+10]`: over
 * registers, numbers (hexadecimal, or `#` and decimal), names of modules and functions
 * and memory in brackets. See `CheckCondition`.
 */
condition?: string, } | { "type": "setCondition", id: number, condition: string | null, } | { "type": "checkCondition", condition: string, } | { "type": "setBreakpoint", id: number, enabled: boolean, } | { "type": "removeBreakpoint", id: number, } | { "type": "pause" } | { "type": "continue" } | { "type": "step", kind: StepKind, } | { "type": "runTo", address: Address, } | { "type": "registers" } | { "type": "setRegister", name: string, value: string, } | { "type": "setNextLine", address: Address, } | { "type": "stack", count: number, } | { "type": "stackWords", count: number, } | { "type": "resolve", address: string, } | { "type": "modules" } | { "type": "region", address: Address, } | { "type": "disassemble", address: Address, before: number, count: number, } | { "type": "setComment", address: Address, comment: string | null, header: string | null, } | { "type": "findCode", find: CodeFind, } | { "type": "cancelFindCode" } | { "type": "codeResults" } & Rows | { "type": "write", address: Address, kind: ValueType | null, value: string, length: number | null, } | { "type": "undoWrite" } | { "type": "assemble", address: Address, text: string, } | { "type": "patch", address: Address, expected: string, bytes: string, } | { "type": "restore", id: number, } | { "type": "addRange", address: Address, kind: ValueType, length: number, } | { "type": "addScript", description: string, text: string | null, parent: number | null, before: number | null, } | { "type": "text", of: TextOf, } | { "type": "script" } & ScriptDo | { "type": "scriptCheck" } | { "type": "console" } | { "type": "study" } | { "type": "pointer" } & PointerDo | { "type": "pointers" } & Rows | { "type": "object" } & ObjectDo | { "type": "known" } | { "type": "suggested" } | { "type": "lookAt", ways: Array<string>, typeName: string | null, 
/**
 * In bytes. Without it as much as the type has, and a little more.
 */
size: number | null, } | { "type": "follow" } & Follow | { "type": "findValue" } & FindValue | { "type": "functions" } | { "type": "connections", address: Address, } | { "type": "class" } & ClassDo | { "type": "classes", text: string, members: boolean, } | { "type": "classDetails", class: ClassName, } | { "type": "classUsers", class: ClassName, member: string, } | { "type": "trace" } & TraceDo | { "type": "traceRows", rows: Rows, open: boolean, turned: Array<number>, } | { "type": "traceRegisters", line: number, } | { "type": "findInTrace", text: string, } | { "type": "setSpeed", speed: number, } | { "type": "option" } & OptionDo | { "type": "options" } | { "type": "choices", id: number, } | { "type": "hotkeys", id: number, } | { "type": "setPlace", id: number, software: boolean, } | { "type": "compareCode", module: Address, } | { "type": "changedCode" } | { "type": "recover", name: string, restore: boolean, } | { "type": "recoverLater" };

/**
 * The outcome of a request.
 */
export type Reply = { "type": "done" } | { "type": "processes", "data": Array<ProcessInfo> } | { "type": "status", "data": Status } | { "type": "messages", "data": Array<MessageRow> } | { "type": "results", "data": Array<HitRow> } | { "type": "watch", "data": number } | { "type": "writeResults", "data": number } | { "type": "breakpoint", "data": number } | { "type": "addGroup", "data": number } | { "type": "copyEntries", "data": string } | { "type": "pasteEntries", "data": Array<number> } | { "type": "disassemble", "data": Array<CodeLine> } | { "type": "registers", "data": RegistersView } | { "type": "stack", "data": Array<FrameRow> } | { "type": "stackWords", "data": Array<StackWord> } | { "type": "touch", "data": TouchView } | { "type": "reached", "data": Array<ReachedRow> } | { "type": "codeResults", "data": Array<CodeHit> } | { "type": "assemble", "data": Replacement } | { "type": "resolve", "data": Address } | { "type": "modules", "data": Array<ModuleRow> } | { "type": "region", "data": RegionRow | null } | { "type": "saveTable", "data": boolean } | { "type": "setValues", "data": Array<Failure> } | { "type": "followPath", "data": PathView } | { "type": "addScript", "data": number } | { "type": "text", "data": string } | { "type": "scriptCheck", "data": CheckView | null } | { "type": "console", "data": ConsoleView } | { "type": "study", "data": StudyView | null } | { "type": "pointers", "data": PointersView } | { "type": "known", "data": KnownView } | { "type": "suggested", "data": SuggestedView } | { "type": "lookAt", "data": ObjectView } | { "type": "follow", "data": Array<ObjectNode> } | { "type": "findValue", "data": Array<ValuePath> } | { "type": "functions", "data": Array<FunctionRow> } | { "type": "connections", "data": ConnectionsView } | { "type": "classes", "data": ClassesView } | { "type": "classDetails", "data": ClassView } | { "type": "classUsers", "data": Array<ClassUse> } | { "type": "traceRows", "data": TraceView } | { "type": "traceRegisters", "data": RegistersView } | { "type": "findInTrace", "data": Array<number> } | { "type": "options", "data": OptionsView } | { "type": "choices", "data": Array<NamedValue> } | { "type": "hotkeys", "data": EntryKeys } | { "type": "changedCode", "data": ChangedView };

export type Rows = { from: number, count: number, };

/**
 * A pointer path as it was read, and where it leads now.
 */
export type PathView = { 
/**
 * The base without brackets.
 */
base: string, offsets: Array<string>, 
/**
 * All of it as one text, such as `[[game.exe+1A2B]+10]+8`.
 */
path: string, 
/**
 * The base, then after each offset. Ends early where the path breaks.
 */
steps: Array<Address>, 
/**
 * What is at the end. None if the path is broken or that cannot be read.
 */
value: string | null, };

/**
 * What a place must be like to stay in the results, with values as the user typed them.
 */
export type Test = { "kind": "exact", "values": string } | { "kind": "bigger", "values": string } | { "kind": "smaller", "values": string } | { "kind": "between", "values": [string, string] } | { "kind": "unknown" } | { "kind": "changed" } | { "kind": "unchanged" } | { "kind": "increased" } | { "kind": "decreased" } | { "kind": "increasedBy", "values": string } | { "kind": "decreasedBy", "values": string } | { "kind": "increasedByPercent", "values": [string, string | null] } | { "kind": "decreasedByPercent", "values": [string, string | null] } | { "kind": "not", "values": Test };

/**
 * Which memory a first scan looks at.
 */
export type Scope = { 
/**
 * Bytes are searched for in code, which is not writable: for them `Yes` counts as `Either`.
 */
writable: Choice, executable: Choice, 
/**
 * Also memory shared through a file or section. Emulators often keep the game's memory there.
 */
shared: boolean, 
/**
 * Only memory from here on, if given.
 */
from: Address | null, 
/**
 * Only memory below here, if given.
 */
to: Address | null, 
/**
 * Values are looked for at multiples of this: 1, 2, 4 or 8. Without it, the size of the
 * value, 4 at most.
 */
align: number | null, };

/**
 * Whether memory must have a property, must not, or may.
 */
export type Choice = "yes" | "no" | "either";

/**
 * Which earlier values a next scan compares with, for tests such as changed or increased.
 * A place that scan did not find fails such a test.
 */
export type Compare = "previous" | "first" | "saved";

export type Access = "write" | "read" | "readOrWrite" | "callers";

export type BreakKind = "code" | "written" | "accessed";

export type StepKind = "into" | "over" | "out";

/**
 * What to find in the code.
 */
export type CodeFind = { "kind": "uses", address: Address, } | { "kind": "callers", address: Address, } | { "kind": "text", text: string, };

export type Edit = { "field": "description", "to": string } | { "field": "address", "to": string } | { "field": "offsets", "to": Array<string> } | { "field": "kind", "to": ValueType } | { "field": "value", "to": string } | { "field": "notation", "to": Notation } | { "field": "style", "to": Style } | { "field": "hideWhenOff", "to": boolean } | { "field": "color", "to": string | null } | { "field": "length", "to": number } | { "field": "hotkeys", "to": Array<HotkeyRow> };

export type GroupEdit = { "field": "description", "to": string } | { "field": "hideWhenOff", "to": boolean } | { "field": "togglesEntries", "to": boolean } | { "field": "passesValues", "to": boolean };

/**
 * A place in the memory of a target. Never a pointer of ours.
 *
 * Travels as hexadecimal text: a JavaScript number cannot hold them all.
 */
export type Address = string;

export type ValueType = "byte" | "short" | "int" | "long" | "float" | "double" | "text" | "bytes" | { "bits": { start: number, length: number, } };

/**
 * How integers are typed and shown. Floats and text look the same in all of them.
 */
export type Notation = "signed" | "unsigned" | "hex" | "binary";

/**
 * How a value is kept in memory, beyond its type. All off is what most programs do.
 */
export type Style = { 
/**
 * Of integers and floats: the most significant byte comes first, as in emulated consoles.
 */
bigEndian: boolean, 
/**
 * Of text: two bytes for each character, as Windows keeps it, instead of UTF-8.
 */
utf16: boolean, 
/**
 * Of what a scan looks for in text: upper and lower case are the same. Letters of English
 * only in UTF-8, and any that has one lower case letter in UTF-16.
 */
ignoreCase: boolean, };

export type ProcessInfo = { pid: number, name: string, 
/**
 * Title of a visible window of the process, empty if it has none.
 */
window: string, };
