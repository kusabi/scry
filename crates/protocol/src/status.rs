//! What clients get to see.

use crate::{Access, Address, BreakKind, Collected, Notation, Style, ValueType};
use crate::{BoxView, QuestionView, RecoveryRow, SpeedView};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Title of a visible window of the process, empty if it has none.
    pub window: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub process: Option<ProcessState>,
    /// None while no debugger is attached.
    pub debugger: Option<DebuggerState>,
    pub scan: Option<ScanState>,
    /// The results that were asked for.
    pub rows: Vec<HitRow>,
    /// From 0 to 1 while a scan runs.
    pub progress: Option<f64>,
    /// Why the last scan did not finish. Gone with the next one.
    pub scan_error: Option<String>,
    pub table: TableState,
    /// The entries of the table, groups apart, in the order they are shown in.
    pub entries: Vec<EntryRow>,
    pub groups: Vec<GroupRow>,
    /// The numbers of the entries and groups as they are shown: each group is followed by what
    /// is in it, whether it is open or not.
    pub order: Vec<u64>,
    pub watches: Vec<WatchRow>,
    /// How many writes can be undone.
    pub undoable: usize,
    pub patches: Vec<PatchRow>,
    /// The scripts that are on, by name, in the order they were turned on.
    pub scripts_on: Vec<String>,
    pub breakpoints: Vec<BreakpointRow>,
    /// Of the four places of the processor that watches and breakpoints share.
    pub slots_used: usize,
    /// Threads of the program that hide from debuggers, and so get no breakpoints or watches.
    pub hidden_threads: usize,
    /// Set while the program is stopped.
    pub paused: Option<PausedRow>,
    /// The search of the code that runs or has results, see `Request::FindCode`.
    pub code_search: Option<CodeSearchState>,
    /// The latest things to tell the user, the last one newest. All of them are in `Request::Messages`.
    pub messages: Vec<MessageRow>,
    pub speed: SpeedView,
    /// The Lua of a script wants to change the program: it waits for an answer.
    pub question: Option<QuestionView>,
    /// A script shows a message or asks for something, and waits.
    pub lua_box: Option<BoxView>,
    /// Unsaved changes of a Scry that ended without warning.
    pub recovery: Option<RecoveryRow>,
    /// An AI uses Scry: how far it may go, in words.
    pub ai: Option<String>,
    /// What the program is made with, if its classes can be read.
    pub framework: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodeSearchState {
    /// Another number for each search.
    pub id: u64,
    /// What it looks for, in words.
    pub what: String,
    pub count: usize,
    /// From 0 to 1 while it runs.
    pub progress: Option<f64>,
    /// Why it did not finish.
    pub error: Option<String>,
    /// What this kind of search cannot find. Clients show it with the results.
    pub cannot: String,
    /// More was found than is kept: these are the first of them.
    pub cut: bool,
}

/// An instruction that a search of the code found.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodeHit {
    /// The instruction, with the function it is in.
    pub line: CodeLine,
    /// For a search by text: the text that the instruction refers to.
    pub text: Option<FoundText>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FoundText {
    /// Where the text is.
    pub address: Address,
    /// As far as it goes, cut at 120 characters.
    pub text: String,
    /// UTF-16, and not UTF-8.
    pub wide: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BreakpointRow {
    pub id: u64,
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    pub size: u64,
    pub kind: BreakKind,
    pub enabled: bool,
    /// Times it stopped the program.
    pub hits: u64,
    /// It only stops the program when this holds.
    pub condition: Option<String>,
    /// Made by a changed byte in the code, and so without limit. Else it takes one of the four
    /// places of the processor.
    pub software: bool,
}

/// Where the program stands while it is stopped.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PausedRow {
    /// The thread that is shown. After `Pause` it is the first one of the program.
    pub thread: u32,
    /// Where that thread stands. At a breakpoint of code it is that address, at one of data
    /// the instruction *after* the one that touched it.
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// The breakpoint that stopped it. None after `Pause`.
    pub breakpoint: Option<u64>,
}

/// Code that was changed.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct PatchRow {
    pub id: u64,
    pub address: Address,
    /// Hexadecimal, what `Restore` puts back.
    pub original: String,
    /// Hexadecimal, what is there now.
    pub bytes: String,
    /// The instructions that were replaced.
    pub before: String,
    /// Those that replaced them.
    pub after: String,
}

/// What a typed instruction comes to, before it is written. For `Patch`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Replacement {
    /// Hexadecimal, what is there now.
    pub expected: String,
    /// Hexadecimal, what would be there, `nop`s to fill up included.
    pub bytes: String,
    /// How many of them.
    pub nops: usize,
    /// The new instructions.
    pub lines: Vec<CodeLine>,
    /// Instructions after the first that would be lost too.
    pub overwritten: Vec<CodeLine>,
}

/// The file of the table.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TableState {
    /// None while it was not saved or opened.
    pub path: Option<String>,
    pub unsaved: bool,
    /// Whether there is a change for `Request::UndoTable` to take back.
    pub can_undo: bool,
    pub can_redo: bool,
    /// Files opened or saved lately, the last one first.
    pub recent: Vec<String>,
    /// Tables about the program that was attached to, the likeliest first: recent ones, and
    /// others near them. Empty while one of them, or a table for the program, is in use.
    pub offers: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ProcessState {
    pub pid: u32,
    pub name: String,
    pub running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DebuggerState {
    Attached,
    /// It waits until the process can go on safely without it.
    Leaving,
    /// The program is stopped, see `Status::paused`.
    Paused,
    /// A step is under way: the program runs, and stands still again when the step is done.
    /// `Continue` gives it up, which is the way out of one that never ends.
    Stepping,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ScanState {
    /// Another number whenever the results are other ones.
    pub id: u64,
    pub kind: ValueType,
    pub notation: Notation,
    /// Absent from an engine from before it, which means all off.
    pub style: Style,
    pub count: usize,
    pub can_undo: bool,
    /// Whether `SaveScan` kept results to compare with.
    pub saved: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct HitRow {
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// What is there now. None if it cannot be read.
    pub value: Option<String>,
    /// What the scan found.
    pub previous: String,
    /// What the first scan found. None if it did not find this place.
    pub first: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EntryRow {
    pub id: u64,
    /// The entry or group it is in. None at the top of the table.
    pub parent: Option<u64>,
    /// How many entries and groups it is inside of.
    pub depth: usize,
    pub description: String,
    /// What the entry keeps: `module+offset`, a plain address, `+offset` from the entry it is in, or a whole
    /// pointer path.
    pub place: String,
    /// Where the path starts: `module+offset`, a plain address or `+offset`.
    pub base: String,
    /// Offsets of the pointer path, in hexadecimal. The first is followed first.
    pub offsets: Vec<String>,
    /// Where the path leads, step by step: the base, then after each offset. Ends early where
    /// the path breaks.
    pub steps: Vec<Address>,
    /// Where the value is now. None while its module is not loaded or its path is broken.
    pub address: Option<Address>,
    pub kind: ValueType,
    pub notation: Notation,
    pub style: Style,
    /// In bytes.
    pub length: usize,
    pub value: Option<String>,
    pub frozen: bool,
    /// Entries in it, at any depth.
    pub count: usize,
    /// Whether what is in it shows only while it is frozen.
    pub hide_when_off: bool,
    /// `RRGGBB`, if it has a colour of its own.
    pub color: Option<String>,
    /// What the value is called in the entry's list of choices.
    pub label: Option<String>,
    /// It has such a list, see `Request::Choices`.
    pub choices: bool,
    /// Its keys, such as `Ctrl+F1`.
    pub hotkeys: Vec<String>,
}

/// A group of the table. It shares its numbers with the entries.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GroupRow {
    pub id: u64,
    pub parent: Option<u64>,
    pub depth: usize,
    pub description: String,
    /// Whether what is in it shows only while `state` is not off.
    pub hide_when_off: bool,
    /// Whether turning it on or off does the same to its entries.
    pub toggles_entries: bool,
    /// Whether a value typed for it goes to all of its entries.
    pub passes_values: bool,
    /// Whether it is on. Of its entries if it has some and `toggles_entries` is set, else its own. One that hides what is
    /// in it has its own too while nothing in it is frozen.
    pub state: GroupState,
    /// Entries in it, those in groups in it too.
    pub count: usize,
    /// It is a script, see `Request::Script`.
    pub script: bool,
    /// From 0 to 1 while it is being turned on or off.
    pub turning: Option<f32>,
    /// Its Lua goes on by itself, at this interval in milliseconds.
    pub timer: Option<u32>,
    pub color: Option<String>,
    pub hotkeys: Vec<String>,
    /// Set for a type of value that Scry does not know: its name. It is saved as it was.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GroupState {
    Off,
    /// Only some of its entries are on.
    Some,
    On,
}

/// An entry that a change to several could not make.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Failure {
    pub id: u64,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct WatchRow {
    pub id: u64,
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    pub size: u64,
    pub access: Access,
    pub active: bool,
    /// It ended by itself, as the program got too slow.
    pub limited: bool,
    pub found: Vec<TouchRow>,
    /// Only for `Request::Collect`: how many places it met. The rows are in `Request::Reached`.
    pub collected: Option<Collected>,
}

/// An instruction that touched a watched place.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TouchRow {
    /// None if it cannot be read any more.
    pub instruction: Option<CodeLine>,
    /// Where the instruction is: what `Request::Touch` takes.
    pub next: Address,
    /// `module+offset` of `next`, if it is in a module.
    pub next_location: Option<String>,
    pub count: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct CodeLine {
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// Hexadecimal, two digits for each byte.
    pub bytes: String,
    pub text: String,
    /// The same text in its parts.
    pub tokens: Vec<CodeToken>,
    /// The function it is in, as far as that is known. Only in a listing.
    pub function: Option<FunctionRef>,
    /// Where it jumps or calls to. Only in a listing.
    pub target: Option<TargetRef>,
    /// The comment beside the line, from the table. Only in a listing.
    pub comment: Option<String>,
    /// The text above the line, from the table. Only in a listing.
    pub header: Option<String>,
}

/// A part of an instruction.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct CodeToken {
    pub kind: TokenKind,
    pub text: String,
    /// What the address that it is has for a name.
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TokenKind {
    Mnemonic,
    Register,
    Number,
    Address,
    Keyword,
    Plain,
}

/// Something that the user is told.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct MessageRow {
    /// Goes up with each.
    pub id: u64,
    pub text: String,
    pub error: bool,
    /// It is about what the user just did, and not about what goes on by itself.
    pub asked: bool,
    /// Seconds since it was said.
    pub age: u64,
}

/// A function, by its names.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FunctionRef {
    pub start: Address,
    /// `module.Function`, if it has a name.
    pub name: Option<String>,
    /// `module+offset`, if it is in a module.
    pub place: Option<String>,
    /// Whether the start is a guess, and not from the unwind tables.
    pub guessed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct TargetRef {
    pub address: Address,
    /// Read from a place in memory, as calls to imported functions do.
    pub through: bool,
    pub name: Option<String>,
    pub place: Option<String>,
    /// The first line of what the table says of it.
    pub note: Option<String>,
}
