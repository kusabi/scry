//! What clients can ask. What a user typed is sent as typed, so that every client reads it alike.

use crate::{
    Address, CodeHit, CodeLine, Compare, Failure, FrameRow, HitRow, MessageRow, ModuleRow, Notation, ProcessInfo,
    ReachedRow, RegionRow, RegistersView, Replacement, Scope, StackWord, Status, Style, Test, TouchView, ValueType,
};
use crate::{
    ChangedView, CheckView, ClassDo, ClassName, ClassView, ClassesView, ConnectionsView, ConsoleView, EntryKeys,
    FindValue, Follow, FunctionRow, KnownView, NamedValue, ObjectDo, ObjectNode, ObjectView, OptionDo, OptionsView,
    PointerDo, PointersView, ScriptDo, StudyView, SuggestedView, TextOf, TraceDo, TraceView, ValuePath,
};
pub use kinds::{Access, BreakKind, CodeFind, Edit, GroupEdit, StepKind};
use serde::{Deserialize, Serialize};

mod kinds;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    /// All running processes.
    Processes,
    /// Scans belong to one process and start afresh. The table stays, with nothing frozen.
    Attach {
        pid: u32,
    },
    /// Takes patches back first, and fails if one cannot be. With `keep_patches` the code stays
    /// as it is now, and is forgotten.
    Detach {
        keep_patches: bool,
    },
    /// Everything that the user was told, the oldest first. Answers with `Reply::Messages`.
    Messages,
    /// How things are, with the results that are on screen: one message for each look.
    Status {
        rows: Option<Rows>,
    },
    /// A first scan if there is none, else a next one, which keeps the kind and scope of the first.
    /// Runs in the background, see `Status::progress`.
    Scan {
        kind: ValueType,
        test: Test,
        #[serde(default)]
        scope: Scope,
        /// How values are typed and shown in the results. A next scan keeps that of the first.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(as = "Option<Notation>", optional))]
        notation: Notation,
        /// Byte order of numbers, and encoding and case of text. A next scan keeps that of the
        /// first, and an entry added from the results keeps it too.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(as = "Option<Style>", optional))]
        style: Style,
        /// What a test that compares looks at. Only in a next scan.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(as = "Option<Compare>", optional))]
        compare: Compare,
    },
    CancelScan,
    UndoScan,
    /// Keeps the present results and their values for `Compare::Saved`, until a new scan.
    SaveScan,
    /// Forgets the results.
    NewScan,
    /// Rows of the results. At most 1000 at a time.
    Results(Rows),
    /// Puts these results in the table.
    AddResults {
        addresses: Vec<Address>,
    },
    /// Writes one value, typed as in the scan, to these results. It must be as long as a result.
    /// Each write can be taken back with `UndoWrite`. Answers with `Reply::WriteResults`.
    WriteResults {
        addresses: Vec<Address>,
        value: String,
    },
    /// Takes these out of the results. `UndoScan` brings them back, as it does for a scan.
    RemoveResults {
        addresses: Vec<Address>,
    },
    AddAddress {
        address: String,
        kind: ValueType,
    },
    /// Where a pointer path leads, and what is there, without changing anything: for an entry
    /// being typed. Brackets in `base` are split into offsets, which come before `offsets`.
    /// Answers with `Reply::FollowPath`.
    FollowPath {
        /// The entry it is for, if any: a `+offset` base starts from what that one is in.
        id: Option<u64>,
        base: String,
        offsets: Vec<String>,
        kind: ValueType,
        notation: Notation,
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(as = "Option<Style>", optional))]
        style: Style,
        /// In bytes, for text and bytes.
        length: usize,
    },
    EditEntry {
        id: u64,
        edit: Edit,
    },
    /// Makes these changes, in this order, to each of these entries, as one step of the table's
    /// history. It ends at the first that fails.
    EditEntries {
        ids: Vec<u64>,
        edits: Vec<Edit>,
    },
    /// Sets one value for all of these entries. Those that fail are in the reply.
    SetValues {
        ids: Vec<u64>,
        value: String,
    },
    /// For a group: sets its own state, and if `toggles_entries` is set that of its entries too.
    /// Those that cannot be frozen are left, and told.
    SetFrozen {
        id: u64,
        frozen: bool,
    },
    /// Entries and groups, with what is in them. Freezing stops with them.
    RemoveEntries {
        ids: Vec<u64>,
    },
    /// A new group, answered with `Reply::Group`. At the end of the table or of the entry
    /// or group `parent`, or before `before`, which must be in the same place.
    AddGroup {
        parent: Option<u64>,
        before: Option<u64>,
        /// Entries and groups to move into it, as part of the same step.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(as = "Option<Vec<u64>>", optional))]
        ids: Vec<u64>,
    },
    /// Puts entries and groups into the entry or group `parent`, or the top of the table, before
    /// `before` or at the end. Keeps the order they are shown in. Each goes with what is in it.
    MoveEntries {
        ids: Vec<u64>,
        parent: Option<u64>,
        before: Option<u64>,
    },
    EditGroup {
        id: u64,
        edit: GroupEdit,
    },
    /// Takes back the last change to the table: to its entries, groups or comments, by any
    /// client. What it takes away or moves elsewhere is no longer frozen, and nothing is written
    /// to the target. A new or opened table starts without a history.
    UndoTable,
    /// Makes the last change that `UndoTable` took back again.
    RedoTable,
    /// An entry for each of these addresses, as one step.
    AddAddresses {
        addresses: Vec<Address>,
        kind: ValueType,
    },
    /// These entries and groups, with what is in them, as the text of a table file that
    /// holds only them. Answers with `Reply::CopyEntries`. Cutting is this and `RemoveEntries`.
    CopyEntries {
        ids: Vec<u64>,
    },
    /// Adds what such a text holds, as new entries and groups: into the entry or group `parent` or the top
    /// of the table, before `before` or at the end. Answers with `Reply::PasteEntries`.
    PasteEntries {
        text: String,
        parent: Option<u64>,
        before: Option<u64>,
    },
    /// Empties the table and leaves its file. Refused with unsaved changes, unless `discard`.
    NewTable {
        discard: bool,
    },
    /// Replaces the table with that of a file, given by its full path. Refused like `NewTable`.
    OpenTable {
        path: String,
        discard: bool,
    },
    /// To `path`, or to the file the table is from. Answers false, and writes nothing, if that
    /// file holds something that would be lost: ask the user, then send `overwrite`.
    SaveTable {
        path: Option<String>,
        overwrite: bool,
    },
    /// Finds the code that touches a place, see `Status::watches`. Attaches the debugger.
    Watch {
        address: Address,
        /// In bytes.
        size: u64,
        access: Access,
    },
    /// Finds the places in memory that the instruction at `address` works on, at most
    /// `MOST_REACHED`, see `WatchRow::collected`. Takes one of the four places of the processor.
    Collect {
        address: Address,
    },
    /// Rows of what a `Collect` met, most often first. At most 1000.
    Reached {
        watch: u64,
        rows: Rows,
    },
    /// Keeps what it found. The debugger leaves with the last one.
    StopWatch {
        id: u64,
    },
    /// Watches again with one that was stopped. It keeps its number and what it found.
    ResumeWatch {
        id: u64,
    },
    /// What the instruction of a `TouchRow` worked with, the latest time it ran.
    Touch {
        watch: u64,
        next: Address,
    },
    /// Stops it too, if need be.
    RemoveWatch {
        id: u64,
    },
    /// Stops the program when it runs the code at `address`, or writes or touches `size` bytes
    /// there. Shares the four places of the processor with watches, see `Status::slots_used`.
    AddBreakpoint {
        address: Address,
        /// In bytes. Ignored for code.
        size: u64,
        kind: BreakKind,
        /// It only stops the program when this holds, such as `rcx == [game.exe+10]`: over
        /// registers, numbers (hexadecimal, or `#` and decimal), names of modules and functions
        /// and memory in brackets. See `CheckCondition`.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(optional))]
        condition: Option<String>,
    },
    /// Changes or takes away the condition of a breakpoint. Fails with what is wrong with it.
    SetCondition {
        id: u64,
        condition: Option<String>,
    },
    /// Whether the text of a condition can be read: done, or a failure that says what is wrong
    /// and where. For telling a person while they type.
    CheckCondition {
        condition: String,
    },
    /// An off breakpoint keeps its place in the list, and gives up its place in the processor.
    SetBreakpoint {
        id: u64,
        enabled: bool,
    },
    RemoveBreakpoint {
        id: u64,
    },
    /// Stops the program wherever it is, see `Status::paused`. It stays so until `Continue`,
    /// the last client goes away, or no client has looked at the status for a while.
    Pause,
    Continue,
    /// While the program is stopped: the thread that stopped goes on as `kind` says, and the
    /// program runs until it stands still again, see `Status::paused`. Meanwhile the debugger
    /// is `Stepping`. Over and out, and `RunTo`, need one of the four places of the processor.
    Step {
        kind: StepKind,
    },
    /// While the program is stopped: it runs until any thread gets to `address`.
    RunTo {
        address: Address,
    },
    /// The registers of the thread that is shown, while the program is stopped.
    Registers,
    /// Changes one register of the thread that is shown: `rax` to `r15`, `rip`, `eflags` or one
    /// of its bits such as `zf` (0 or 1), `mxcsr`, `st0` to `st7` as a number, and `xmm0` to
    /// `xmm15` as 32 hexadecimal digits. The others are in hexadecimal, too. Writes to the program.
    SetRegister {
        name: String,
        value: String,
    },
    /// Makes the thread that is shown go on at `address`, as the next line to run. Writes to the
    /// program.
    SetNextLine {
        address: Address,
    },
    /// The calls that led to where the program stands, the latest first. At most 256.
    Stack {
        count: usize,
    },
    /// The top of the stack of the thread that is shown, while the program is stopped. At
    /// most 256.
    StackWords {
        count: usize,
    },
    /// Where a place is now, as a user types it: hexadecimal, `module+offset` or
    /// `module.Function+offset`.
    Resolve {
        address: String,
    },
    /// The programs and libraries of the attached process, in the order of the loader.
    Modules,
    /// Protection, bounds and module of the memory at an address.
    Region {
        address: Address,
    },
    /// Instructions around an address, `before` of them ahead of it. At most 1000.
    Disassemble {
        address: Address,
        before: usize,
        count: usize,
    },
    /// Sets the comments at a line of code, which the table keeps: `comment` beside the line,
    /// `header` above it. Without one it stays as it is, and an empty one is taken away.
    SetComment {
        address: Address,
        comment: Option<String>,
        header: Option<String>,
    },
    /// Looks through the code for what names an address, calls a function or refers to a text,
    /// without running or touching the target. Runs in the background, see
    /// `Status::code_search`. It replaces an earlier search.
    FindCode {
        find: CodeFind,
    },
    /// Drops the search that runs, or its results.
    CancelFindCode,
    /// Rows of the results of the search. At most 1000 at a time.
    CodeResults(Rows),
    /// Changes the memory of the target, code too. `value` is read as `kind`, or without one as
    /// hexadecimal bytes. It is repeated to fill `length` bytes, if that is more.
    Write {
        address: Address,
        kind: Option<ValueType>,
        value: String,
        length: Option<usize>,
    },
    /// Puts back what was there before the last `Write` or `Patch`.
    UndoWrite,
    /// What typing an instruction over another would write, see `Replacement`. Writes nothing.
    Assemble {
        address: Address,
        text: String,
    },
    /// Changes code, if it still holds `expected`. Both are hexadecimal, of the same length.
    /// Listed in `Status::patches`, and taken back on detach unless that says to keep them.
    Patch {
        address: Address,
        expected: String,
        bytes: String,
    },
    /// Takes one patch back.
    Restore {
        id: u64,
    },
    /// An entry in the table for `length` bytes: for a text, which has no size of its own.
    AddRange {
        address: Address,
        kind: ValueType,
        length: usize,
    },

    // Scripts of the table, and its Lua.
    /// A new script, answered with its number. Without a text it starts with two empty halves.
    /// Placed like a new group, see `AddGroup`.
    AddScript {
        description: String,
        text: Option<String>,
        parent: Option<u64>,
        before: Option<u64>,
    },
    Text {
        of: TextOf,
    },
    Script(ScriptDo),
    ScriptCheck,
    Console,
    Study,

    // Pointer scans.
    Pointer(PointerDo),
    /// The ways that were found, with these rows of their list. At most 1000.
    Pointers(Rows),

    // Objects, and the types and globals of the table.
    Object(ObjectDo),
    Known,
    Suggested,
    /// What is in an object. `ways` are addresses as typed: the object, then others to compare.
    /// Without a type all of it is guessed.
    LookAt {
        ways: Vec<String>,
        type_name: Option<String>,
        /// In bytes. Without it as much as the type has, and a little more.
        size: Option<usize>,
    },
    /// An object of a type, and those that its fields lead to.
    Follow(Follow),
    FindValue(FindValue),

    // Functions, and the classes that a program was built with.
    Functions,
    /// What calls the function that starts here, and what it calls.
    Connections {
        address: Address,
    },
    Class(ClassDo),
    /// Classes whose name holds the text, and with `members` also fields, methods and texts of
    /// their code. At most 500 rows.
    Classes {
        text: String,
        members: bool,
    },
    ClassDetails {
        class: ClassName,
    },
    /// Whose code names a member of a class.
    ClassUsers {
        class: ClassName,
        member: String,
    },

    // What a thread did.
    Trace(TraceDo),
    /// Rows of the latest trace. Calls show what is in them as `open` says, but for those in
    /// `turned`, which do the other.
    TraceRows {
        rows: Rows,
        open: bool,
        turned: Vec<u32>,
    },
    /// The registers right before a line of the trace ran.
    TraceRegisters {
        line: u32,
    },
    /// The lines of the trace that have to do with a number (a register or value becomes it, or
    /// an address is used), or from which on a condition holds. At most 10000.
    FindInTrace {
        text: String,
    },

    // The rest.
    /// How fast the program's clock goes: from 0.01 to 100, and 1 is normal.
    SetSpeed {
        speed: f64,
    },
    Option(OptionDo),
    Options,
    /// What an entry can be set to by name.
    Choices {
        id: u64,
    },
    Hotkeys {
        id: u64,
    },
    /// Makes a breakpoint or watch one in the code (`software`), or one of the processor's four.
    SetPlace {
        id: u64,
        software: bool,
    },
    /// Compares the code of the module that starts here with its file.
    CompareCode {
        module: Address,
    },
    ChangedCode,
    /// Opens the unsaved changes of `Status::recovery`, or throws them away.
    Recover {
        name: String,
        restore: bool,
    },
    /// Asks about them again the next time the engine starts.
    RecoverLater,
}

/// The outcome of a request.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant, reason = "there is only one reply at a time")]
pub enum Reply {
    Done,
    Processes(Vec<ProcessInfo>),
    Status(Status),
    Messages(Vec<MessageRow>),
    Results(Vec<HitRow>),
    /// The number of a new watch.
    Watch(u64),
    /// How many of the places of `WriteResults` could not be written.
    WriteResults(usize),
    /// The number of a new breakpoint.
    Breakpoint(u64),
    /// The number of a new group.
    AddGroup(u64),
    /// The text to put in the clipboard.
    CopyEntries(String),
    /// The numbers of what was added, at the place it was pasted to.
    PasteEntries(Vec<u64>),
    Disassemble(Vec<CodeLine>),
    Registers(RegistersView),
    Stack(Vec<FrameRow>),
    StackWords(Vec<StackWord>),
    Touch(TouchView),
    Reached(Vec<ReachedRow>),
    CodeResults(Vec<CodeHit>),
    Assemble(Replacement),
    Resolve(Address),
    Modules(Vec<ModuleRow>),
    Region(Option<RegionRow>),
    /// Whether the table was saved.
    SaveTable(bool),
    /// The entries that could not be set, and why.
    SetValues(Vec<Failure>),
    FollowPath(PathView),
    /// The number of a new script.
    AddScript(u64),
    Text(String),
    /// None before the first check.
    ScriptCheck(Option<CheckView>),
    Console(ConsoleView),
    Study(Option<StudyView>),
    Pointers(PointersView),
    Known(KnownView),
    Suggested(SuggestedView),
    LookAt(ObjectView),
    Follow(Vec<ObjectNode>),
    FindValue(Vec<ValuePath>),
    Functions(Vec<FunctionRow>),
    Connections(ConnectionsView),
    Classes(ClassesView),
    ClassDetails(ClassView),
    ClassUsers(Vec<crate::ClassUse>),
    TraceRows(TraceView),
    TraceRegisters(RegistersView),
    FindInTrace(Vec<u32>),
    Options(OptionsView),
    Choices(Vec<NamedValue>),
    Hotkeys(EntryKeys),
    ChangedCode(ChangedView),
}

/// A pointer path as it was read, and where it leads now.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct PathView {
    /// The base without brackets.
    pub base: String,
    pub offsets: Vec<String>,
    /// All of it as one text, such as `[[game.exe+1A2B]+10]+8`.
    pub path: String,
    /// The base, then after each offset. Ends early where the path breaks.
    pub steps: Vec<Address>,
    /// What is at the end. None if the path is broken or that cannot be read.
    pub value: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Rows {
    pub from: usize,
    pub count: usize,
}
