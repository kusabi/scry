//! What the program is doing, and everything it can be told to do.
//!
//! Every change goes through [`Session::apply`] with an [`Action`]: the window,
//! shortcuts and the AI (`ai.rs`) all use the same list.

mod ai;
mod breakpoints;
mod callers;
mod change;
mod changed_code;
mod collector;
mod console;
mod entry;
mod finders;
mod game_code;
mod game_keys;
mod groups;
mod hotkeys;
mod instruction;
mod lua;
mod metadata;
mod pointers;
mod recovery;
mod related;
mod research;
mod script;
mod speed;
mod start;
mod trace;
mod way_list;
mod writes;

pub use ai::{AiAccess, AiLevel, Deed};
pub use breakpoints::{Breakpoint, Breakpoints};
pub use change::Study;
pub use changed_code::{Change, ChangedCode};
pub use console::{Console, Line, LineKind};
pub use entry::{EntryKind, field_type, named_type, type_of};
pub use finders::{Watches, Watching};
pub use game_code::GameCode;
pub use game_keys::GameKey;
pub use groups::OPTIONS;
pub use hotkeys::{HotkeyAction, Hotkeys, Keyboard};
pub use instruction::Replacement;
pub use lua::boxes::LuaBox;
pub use lua::consent::{Consent, LuaRule, Part, PartKind, Question};
pub use lua::records::RecordEdit;
pub use metadata::{ClassKey, GameNames};
pub use pointers::{Aim, PointerSearch, Way, Ways};
pub use recovery::Found;
pub use related::{RelatedSearch, is_same, related_tables};
pub use research::{FieldChange, GLOBALS, GlobalChange, UNKNOWN, is_unnamed, replace_word};
pub use script::ScriptCheck;
pub use scry_core::watch::{Method, hides_threads};
pub use start::StartSearch;
pub use way_list::{Arranged, SortBy, WayList, Wish};
pub use writes::Write;

use scry_core::Memory;
use scry_core::address::{Context, describe};
use scry_core::calls::{Caller, callers_among};
use scry_core::change::By;
use scry_core::code::Disassembler;
use scry_core::dissect::Library;
use scry_core::moment::FloatRegister;
use scry_core::process::{Module, Process};
use scry_core::scan::{Options, Progress, Results, Test, scan, scan_against};
use scry_core::symbols::Symbols;
use scry_core::trace::{Trace, TraceWish};
use scry_core::value::{Style, ValueType};
use scry_core::watch::{Access, Kind, Step};
use scry_table::{Hotkey, LoadError, NodeId, Place, Table, TableText, copy_entries};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum Action {
    Attach(u32),
    Detach,

    NewTable,
    OpenTable(PathBuf),
    /// Opens unsaved changes of a Scry that is gone: the name of a `Found`.
    RestoreRecovery(String),
    DiscardRecovery(String),
    /// Refuses when someone else changed the file, unless told to overwrite.
    SaveTable {
        path: PathBuf,
        overwrite: bool,
    },
    Undo,
    Redo,

    FirstScan(Options, Test),
    NextScan(Test),
    /// A next scan that compares with the values of an earlier one than the last.
    NextScanAgainst(Against, Test),
    /// Keeps the results, with their values, to compare with later. Until `NewScan`.
    SaveScan,
    /// Takes these addresses out of the scan results. `UndoScan` brings them back.
    RemoveResults(Vec<u64>),
    /// One value written to each of these addresses.
    WriteValues {
        addresses: Vec<u64>,
        kind: ValueType,
        style: Style,
        text: String,
    },
    NewScan,
    UndoScan,
    CancelScan,

    AddAddress {
        address: String,
        description: String,
        var_type: String,
        place: Place,
    },
    AddGroup {
        description: String,
        place: Place,
    },
    /// An entry for an array of this many bytes.
    AddByteArray {
        address: String,
        description: String,
        length: usize,
        place: Place,
    },
    RemoveEntries(Vec<NodeId>),
    MoveEntry {
        entry: NodeId,
        place: Place,
    },
    Paste {
        xml: String,
        place: Place,
    },
    SetDescription {
        entry: NodeId,
        text: String,
    },
    SetAddress {
        entry: NodeId,
        address: String,
        offsets: Vec<String>,
    },
    /// One of the original's type names. `length` is for text and bytes.
    SetType {
        entry: NodeId,
        var_type: String,
        length: Option<usize>,
    },
    SetColor {
        entry: NodeId,
        rgb: Option<[u8; 3]>,
    },
    SetHex {
        entry: NodeId,
        on: bool,
    },
    SetSigned {
        entry: NodeId,
        on: bool,
    },
    SetScript {
        entry: NodeId,
        text: String,
    },
    /// The table's own Lua script or its comments. An empty text takes it out of the table.
    SetTableText {
        part: TableText,
        text: String,
    },
    /// Everything the entry editor shows, as one step to undo.
    EditEntry {
        entry: NodeId,
        change: Box<EntryChange>,
    },
    AddScript {
        description: String,
        place: Place,
    },
    /// A new script that has its text already.
    AddWrittenScript {
        description: String,
        text: String,
        place: Place,
    },
    SetValue {
        entry: NodeId,
        text: String,
    },
    /// One of the original's group options, by its name in `OPTIONS`.
    SetOption {
        entry: NodeId,
        name: &'static str,
        on: bool,
    },
    /// Holds a value, or turns a script on. Off: lets go, or runs its `[DISABLE]`.
    /// A script that has to search for code goes on in the background, see `Session::turning`.
    Freeze {
        entry: NodeId,
        on: bool,
    },
    /// Turns scripts off, the latest first, up to the first that fails. Those of deleted entries too.
    TurnOff(Vec<NodeId>),
    /// Stops the search of a script that is being turned on or off, or its waiting for others.
    CancelTurning(NodeId),
    /// Ends the timers that the Lua of a cheat made. The cheat stays on.
    StopTimers(NodeId),
    /// To `Session::question`, by its number: whether the Lua of a cheat may write to the game.
    /// The box of a cheat's Lua: the result of the button that was pressed, None when it was closed, and what
    /// was typed.
    AnswerBox {
        id: u64,
        button: Option<i64>,
        text: String,
    },
    AnswerLua {
        id: u64,
        yes: bool,
    },
    /// Looks for mistakes in a script without changing the game: `Session::check`.
    /// `entry` is what its Lua gets as `memrec`.
    CheckScript {
        text: String,
        entry: Option<NodeId>,
    },
    /// The same for the table's own Lua, which is only read: it has no way to run without doing something.
    CheckLua(String),
    CancelCheck,
    /// Runs Lua in `Session::console`, without a question about writing to the game.
    RunConsole(String),
    CancelConsole,
    ClearConsole,
    /// Reads the code at an address, to write a script that changes it: `Session::study`.
    StudyCode {
        address: u64,
        by: By,
    },
    CancelStudy,
    /// Where the function around a line of code starts: `Session::start_search`.
    FindStart(u64),
    CancelStart,

    WriteMemory {
        address: u64,
        bytes: Vec<u8>,
    },
    /// Puts back what the last `WriteMemory` replaced.
    UndoWrite,
    /// The same for one of `Session::writes`, by its number.
    RestoreWrite(u64),
    /// Puts back all code that was written over, the latest first. What something else has changed since stays.
    RestoreCode,
    /// Forgets what was written over code, so that it stays as it is.
    KeepCode,
    SetComment {
        address: u64,
        comment: String,
        header: String,
    },
    /// The text above a comment's line: a function's signature and notes.
    SetHeader {
        comment: NodeId,
        text: String,
    },
    FindReferences(u64),
    /// Reads the code of the game's own modules, for the texts and fixed addresses in it.
    ReadGameCode,
    /// Compares the code of the module at this base with its file.
    FindChangedCode(u64),
    /// Finds the functions that call the one at this address.
    FindCallers(u64),
    /// Finds the code that gets to a place while the game runs. Goes on until told to stop.
    Watch {
        address: u64,
        size: usize,
        access: Access,
        /// What the value is called.
        name: String,
    },
    /// Finds what calls the function that a line of code is in while the game runs. `start` when it is known already.
    WatchCallers {
        line: u64,
        start: Option<u64>,
    },
    /// Goes on with a watch that was stopped.
    ResumeWatch(u64),
    /// What it found stays.
    StopWatch(u64),
    StopWatches,
    RemoveWatch(u64),
    /// Stops the game right before an instruction, or right after a value was used. Turns one that is there on.
    AddBreakpoint {
        address: u64,
        size: usize,
        access: Access,
        /// Empty: it always stops.
        condition: String,
    },
    TurnBreakpoint {
        id: u64,
        on: bool,
    },
    RemoveBreakpoint(u64),
    /// It only stops when this holds, as in `rcx == [game.exe+10]`. Without text always.
    SetCondition {
        id: u64,
        text: String,
    },
    /// Makes a breakpoint or a watch one of the processor, or one in the code.
    SetKind {
        id: u64,
        kind: Kind,
    },
    /// Stops the running game, wherever it is.
    Pause,
    /// Makes the game run faster or slower: 1 is normal, and puts back what can be.
    SetSpeed(f64),
    /// Changes a register of the thread that stopped, by its number or as `INSTRUCTION`.
    SetRegister {
        register: usize,
        value: u64,
    },
    /// The same for a number with a fraction. Of an ST register only the first 10 bytes count.
    SetFloat {
        register: FloatRegister,
        value: [u8; 16],
    },
    /// Sets or clears one bit of the flags of the thread that stopped.
    SetFlag {
        bit: u32,
        on: bool,
    },
    /// Lets a stopped game run on.
    Continue,
    Step(Step),
    /// Runs until any thread gets to an address, and stops there.
    RunTo(u64),
    /// Records what a thread does from an instruction on. An earlier trace is gone.
    Trace(TraceWish),
    /// Ends the recording. What there is stays.
    CancelTrace,
    /// Ends all watches and breakpoints, as before the program closes. A stopped game goes on.
    LetGo,
    /// Finds ways through pointers that lead to an address in every run. The name is what the value is called.
    FindPointers {
        name: String,
        target: u64,
        settings: scry_core::pointers::Settings,
    },
    /// Ends the search. What an earlier one found stays.
    CancelPointers,
    /// Keeps only the ways found earlier that lead there now, as after a restart of the game.
    ComparePointers(Aim),
    /// Back to the ways there were before the latest search, comparison or file.
    UndoPointers,
    SavePointers(PathBuf),
    OpenPointers(PathBuf),
    /// Empties the list, for another search. `UndoPointers` brings them back.
    ForgetPointers,
    /// Filters and sorts what was found, for `PointerSearch::list`. The ways themselves stay as they are.
    ListPointers(Wish),
    /// A new entry at the end of the table that gets to the value this way. All but its address is as in `like`.
    AddPointer {
        like: EntryChange,
        way: Way,
    },

    AddStructure {
        name: String,
    },
    RenameStructure {
        structure: NodeId,
        name: String,
    },
    /// Makes a field, or changes one. A type that is not there yet is made too.
    EditField {
        structure: String,
        field: Option<NodeId>,
        change: FieldChange,
    },
    RemoveField(NodeId),
    /// Makes a global, or changes one.
    EditGlobal {
        entry: Option<NodeId>,
        change: GlobalChange,
    },
    RemoveGlobal(NodeId),
    RemoveStructure(NodeId),
    /// Reads the names of the game's classes again: `Session::metadata`. By itself that happens when it loads more.
    ReadMetadata,
    /// A class of the game as a type of the table, with the fields that its objects have.
    AddClass(ClassKey),
    /// The user has read what the Intrusive Collector risks. Kept for as long as Scry and the game both run.
    AcceptCollector,
    /// Puts the Intrusive Collector into the game: `GameNames::collector`. The user has said yes to what it risks.
    AttachCollector,
    DetachCollector,
    /// Has the method with this number compiled, attaching the collector first if need be.
    Compile {
        class: ClassKey,
        token: u32,
    },
    /// What the Lua of a cheat changes in entries, as one step to undo.
    EditRecords(Vec<RecordEdit>),
    /// Several changes to the table as one step to undo: all of them, or none.
    Together(Vec<Action>),
}

/// What an entry is to become. What stays the same is not written again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntryChange {
    pub description: String,
    pub color: Option<[u8; 3]>,
    pub address: String,
    /// In the order they are followed. The file has them the other way round.
    pub offsets: Vec<String>,
    /// One of the original's type names, custom ones too.
    pub var_type: String,
    pub length: usize,
    /// For bits: the first of them, how many, and whether they are shown one by one.
    pub bits: (u8, u8, bool),
    /// Text of two bytes per letter.
    pub wide: bool,
    pub hex: bool,
    pub signed: bool,
    pub script: String,
    pub hotkeys: Vec<Hotkey>,
}

/// What is said about an address: beside it, and above it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comment {
    pub comment: String,
    pub header: String,
}

/// A function with a name, see `Session::named_functions`.
#[derive(Clone, Debug)]
pub struct NamedFunction {
    /// The comment in the table. None when only its script names it.
    pub node: Option<NodeId>,
    /// As the table keeps it.
    pub place: String,
    /// None while the program does not have it.
    pub address: Option<u64>,
    pub header: String,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub text: String,
    pub is_error: bool,
    /// It is about something the user did, not about what goes on by itself.
    pub is_asked: bool,
    /// The user has read it.
    pub is_seen: bool,
    /// Goes up with each.
    pub id: u64,
    pub at: Instant,
}

struct Running<T> {
    result: Receiver<T>,
    progress: Arc<Progress>,
}

/// The earlier scan that a next scan compares with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    First,
    /// What `Action::SaveScan` kept.
    Saved,
}

#[derive(Default)]
pub struct ScanState {
    pub results: Option<Arc<Results>>,
    /// The scan it all began with, for the values from back then.
    pub first: Option<Arc<Results>>,
    pub saved: Option<Arc<Results>>,
    earlier: Vec<Arc<Results>>,
    running: Option<Running<Result<Results, String>>>,
    pub took: Duration,
    /// Why the last one did not finish.
    pub error: Option<String>,
    /// The AI started it. The user's own is not for the AI to throw away.
    is_ai: bool,
    started: Option<Instant>,
}

impl ScanState {
    /// New results, with the ones before them kept for `UndoScan`.
    fn replace(&mut self, results: Arc<Results>) {
        self.earlier.extend(self.results.replace(results));
        // Each step may hold gigabytes in its temporary file.
        if self.earlier.len() > 3 {
            self.earlier.remove(0);
        }
    }

    /// How far a running scan is, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.running.as_ref().map(|r| r.progress.fraction())
    }

    /// How long the running scan has been at it.
    pub fn running_for(&self) -> Option<Duration> {
        self.running.as_ref().and(self.started).map(|s| s.elapsed())
    }

    pub fn can_undo(&self) -> bool {
        !self.earlier.is_empty() && self.running.is_none()
    }
}

#[derive(Default)]
pub struct References {
    pub target: u64,
    pub found: Vec<u64>,
    running: Option<Running<Vec<u64>>>,
}

impl References {
    /// How far a running search is, from 0 to 1.
    pub fn progress(&self) -> f64 {
        self.running.as_ref().map_or(1.0, |r| r.progress.fraction().into())
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Ends the search. Nothing is found by it.
    pub fn cancel(&mut self) {
        if let Some(running) = self.running.take() {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

/// Who calls a function. Apart from `References`, which hold what the user searched for.
#[derive(Default)]
pub struct Callers {
    pub target: u64,
    pub found: Vec<Caller>,
    /// Goes up with every answer.
    pub revision: u64,
    running: Option<Running<Vec<Caller>>>,
}

impl Callers {
    /// How far a running search is, from 0 to 1.
    pub fn progress(&self) -> f64 {
        self.running.as_ref().map_or(1.0, |r| r.progress.fraction().into())
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn cancel(&mut self) {
        if let Some(running) = self.running.take() {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

/// An error that the window can offer a way out of.
pub const CHANGED_ON_DISK: &str = "the file was changed by another program since it was opened";

#[derive(Default)]
pub struct Session {
    pub table: Table,
    pub process: Option<Arc<Process>>,
    pub modules: Arc<Vec<Module>>,
    /// What the modules of the game call their places.
    pub library_names: Arc<Symbols>,
    /// Set by the window: addresses are shown as module+offset, not by name.
    pub hide_names: Arc<AtomicBool>,
    pub scan: ScanState,
    pub references: References,
    pub changed_code: ChangedCode,
    pub callers: Callers,
    /// What has been read of the game's code.
    code: Arc<Library>,
    pub game_code: GameCode,
    pub watches: Watches,
    pub breakpoints: Breakpoints,
    /// The latest one, whether it still records or not.
    pub trace: Option<Arc<Trace>>,
    pub pointers: PointerSearch,
    /// The names the game was built with.
    pub metadata: GameNames,
    /// The games for which the user has accepted what the collector risks.
    collector_games: Vec<Arc<Process>>,
    pub messages: Vec<Message>,
    /// Goes up when the process or its modules change.
    pub process_revision: u64,
    frozen: HashMap<NodeId, Vec<u8>>,
    /// Groups that are on. They hold and write nothing themselves.
    active_groups: HashSet<NodeId>,
    /// Scripts that are on, in the order they were turned on.
    scripts: Vec<script::On>,
    /// Goes up when a script is turned on or off.
    pub scripts_revision: u64,
    /// What is being turned on or off. Scripts only wait here while one of them searches.
    turns: VecDeque<script::Turn>,
    /// What the Lua of the first of those wants to have turned before it goes on.
    nested: Option<script::Turn>,
    /// Lua of cheats that goes on while they are on.
    timers: lua::timers::Timers,
    /// Why the latest of those failed.
    pub turn_error: Option<String>,
    pub check: Option<ScriptCheck>,
    pub console: Console,
    pub study: Option<Study>,
    pub start_search: Option<StartSearch>,
    pub hotkeys: Hotkeys,
    /// When the Lua of cheats may write to the game.
    pub consent: Consent,
    /// Who watches and breakpoints are caught by. A setting of the user, not of the table.
    pub debugger: Method,
    /// What makes the game faster or slower, once that was asked for.
    speed: Option<scry_core::speed::Speed>,
    /// Names that scripts gave to places in the game, in lower case.
    registered: HashMap<String, u64>,
    /// The table's Lua script while it runs, with the names and comments it gave.
    table_script: Option<lua::table_script::TableScript>,
    /// That script itself, from the question whether it may run.
    table_run: Option<lua::table_script::TableRun>,
    /// The table's revision that was last looked at, and the Lua source the script was started with.
    table_lua: (u64, Option<String>),
    /// Goes up when that script names something else.
    pub names_revision: u64,
    symbols: HashMap<String, String>,
    symbols_revision: Option<u64>,
    /// The file as we last read or wrote it.
    on_disk: Option<String>,
    /// Copies of unsaved changes.
    recovery: recovery::Recovery,
    checked: Option<Instant>,
    writes: Vec<Write>,
    write_count: u64,
    /// What an AI may do, and did.
    pub ai: AiAccess,
}

impl Session {
    /// Starts the thread that holds frozen values, so that this also works while the window is hidden.
    pub fn start() -> Arc<Mutex<Session>> {
        let session = Arc::new(Mutex::new(Session::default()));
        let weak = Arc::downgrade(&session);
        let listener = weak.clone();
        std::thread::spawn(move || hotkeys::listen(&listener));
        std::thread::spawn(move || {
            const EACH: Duration = Duration::from_millis(50);
            let mut next = Instant::now();
            while let Some(session) = weak.upgrade() {
                let rest = {
                    let mut session = session.lock().unwrap_or_else(|e| e.into_inner());
                    if Instant::now() >= next {
                        session.tick();
                        next = Instant::now() + EACH;
                    } else {
                        // Timers of cheats may be faster than that.
                        session.poll_scripts();
                    }
                    session.rest()
                };
                drop(session);
                std::thread::sleep(rest.min(next.saturating_duration_since(Instant::now())));
            }
        });
        session
    }

    /// An error is about something the user just did: they get to see it at once. Else: `warn`.
    pub fn say(&mut self, text: impl Into<String>, is_error: bool) {
        self.tell(text.into(), is_error, true);
    }

    /// An error in what goes on by itself.
    pub fn warn(&mut self, text: impl Into<String>) {
        self.tell(text.into(), true, false);
    }

    fn tell(&mut self, text: String, is_error: bool, is_asked: bool) {
        let id = self.messages.last().map_or(1, |last| last.id + 1);
        self.messages.push(Message { text, is_error, is_asked, is_seen: false, id, at: Instant::now() });
        if self.messages.len() > 500 {
            self.messages.remove(0);
        }
    }

    /// Does it, and reports a failure as a message.
    pub fn run(&mut self, action: Action) -> bool {
        match self.apply(action) {
            Ok(()) => true,
            Err(text) => {
                self.say(text, true);
                false
            }
        }
    }

    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::Attach(pid) => self.attach(pid)?,
            Action::Detach => self.detach(),

            Action::NewTable => self.use_table(Table::default(), None),
            Action::OpenTable(path) => {
                let table = Table::load(&path).map_err(|e| match e {
                    LoadError::Io(e) => format!("cannot open {}: {e}", path.display()),
                    e => format!("{}: {e}", path.display()),
                })?;
                let source = table.to_xml();
                self.use_table(table, Some(source));
            }
            Action::RestoreRecovery(name) => self.restore_recovery(&name)?,
            Action::DiscardRecovery(name) => self.discard_recovery(&name),
            Action::SaveTable { path, overwrite } => self.save(path, overwrite)?,
            Action::Undo => {
                let held = self.places_held();
                self.table.undo();
                self.let_go_moved(held);
                self.drop_missing();
            }
            Action::Redo => {
                let held = self.places_held();
                self.table.redo();
                self.let_go_moved(held);
                self.drop_missing();
            }

            Action::FirstScan(options, test) => self.start_scan(options, test, None, None)?,
            Action::NextScan(test) => {
                let previous = self.scan.results.clone().ok_or("there is no scan to continue")?;
                self.start_scan(previous.options.clone(), test, Some(previous), None)?;
            }
            Action::NextScanAgainst(which, test) => {
                let previous = self.scan.results.clone().ok_or("there is no scan to continue")?;
                let against = match which {
                    Against::First => self.scan.first.clone().ok_or("there is no first scan")?,
                    Against::Saved => self.scan.saved.clone().ok_or("no scan has been saved")?,
                };
                self.start_scan(previous.options.clone(), test, Some(previous), Some(against))?;
            }
            Action::SaveScan => {
                if self.scan.running.is_some() {
                    return Err("a scan is running".into());
                }
                self.scan.saved = Some(self.scan.results.clone().ok_or("there are no scan results")?);
            }
            Action::RemoveResults(addresses) => {
                if self.scan.running.is_some() {
                    return Err("a scan is running".into());
                }
                let results = self.scan.results.as_ref().ok_or("there are no scan results")?;
                let left = results.without(&addresses.into_iter().collect());
                self.scan.replace(Arc::new(left));
            }
            Action::WriteValues { addresses, kind, style, text } => {
                self.write_values(&addresses, kind, style, &text)?
            }
            Action::NewScan => {
                self.cancel_scan();
                self.scan = ScanState::default();
            }
            Action::UndoScan => {
                if self.scan.can_undo() {
                    self.scan.results = self.scan.earlier.pop();
                }
            }
            Action::CancelScan => self.cancel_scan(),

            Action::AddAddress { address, description, var_type, place } => {
                self.table.edit(|e| {
                    let entry = e.add_entry(place, &description);
                    e.set(entry, "VariableType", Some(&var_type));
                    set_length(e, entry, &var_type, None);
                    e.set(entry, "Address", Some(&address));
                });
            }
            Action::AddByteArray { address, description, length, place } => {
                self.table.edit(|e| {
                    let entry = e.add_entry(place, &description);
                    e.set(entry, "VariableType", Some("Array of byte"));
                    set_length(e, entry, "Array of byte", Some(length));
                    e.set(entry, "Address", Some(&address));
                });
            }
            Action::AddGroup { description, place } => {
                self.table.edit(|e| {
                    let entry = e.add_entry(place, &description);
                    e.set_flag(entry, "GroupHeader", true);
                });
            }
            Action::RemoveEntries(entries) => {
                self.table.edit(|e| entries.iter().for_each(|entry| e.remove_entry(*entry)));
                self.drop_missing();
            }
            Action::MoveEntry { entry, place } => {
                if !self.table.edit(|e| e.move_entry(entry, place)) {
                    self.table.undo();
                    return Err("an entry cannot go inside itself".into());
                }
            }
            Action::Paste { xml, place } => {
                let from = Table::parse(&xml).map_err(|_| "the clipboard holds no table entries")?;
                self.table.edit(|e| e.paste(&from, place));
            }
            Action::SetDescription { entry, text } => self.table.edit(|e| e.set_description(entry, &text)),
            Action::SetAddress { entry, address, offsets } => {
                self.frozen.remove(&entry);
                self.table.edit(|e| {
                    e.set(entry, "Address", Some(&address));
                    e.set_offsets(entry, &offsets);
                });
            }
            Action::SetType { entry, var_type, length } => {
                self.frozen.remove(&entry);
                self.table.edit(|e| {
                    e.set(entry, "VariableType", Some(&var_type));
                    e.set(entry, "CustomType", None);
                    set_length(e, entry, &var_type, length);
                });
            }
            Action::SetColor { entry, rgb } => self.table.edit(|e| e.set_color(entry, rgb)),
            Action::SetHex { entry, on } => self.table.edit(|e| e.set_flag(entry, "ShowAsHex", on)),
            Action::SetSigned { entry, on } => {
                self.table.edit(|e| e.set(entry, "ShowAsSigned", Some(if on { "1" } else { "0" })));
            }
            Action::SetScript { entry, text } => {
                self.table.edit(|e| e.set(entry, "AssemblerScript", Some(&text)));
            }
            Action::SetTableText { part, text } => {
                // Or there would be a step to undo that changes nothing.
                if self.table.changes_text(part, &text) {
                    self.table.edit(|e| e.set_text_of(part, &text));
                }
            }
            Action::EditEntry { entry, change } => self.edit_entry(entry, *change),
            Action::AddScript { description, place } => {
                self.add_script(&description, "[ENABLE]\n\n[DISABLE]\n", place);
            }
            Action::AddWrittenScript { description, text, place } => self.add_script(&description, &text, place),
            Action::SetValue { entry, text } => {
                self.process()?;
                self.set_values_inside(entry, &text);
                // A group has none of its own.
                if !(self.kind(entry) == EntryKind::Group && self.table.option(entry, "moRecursiveSetValue")) {
                    self.set_value(entry, &text).map_err(|e| self.about(entry, e))?;
                }
            }
            Action::SetOption { entry, name, on } => {
                self.table.edit(|e| e.set_option(entry, name, on));
            }
            // Scripts, groups, and what takes what is inside along.
            Action::Freeze { entry, on }
                if matches!(self.kind(entry), EntryKind::Script | EntryKind::Group)
                    || self.with_children(entry, on).len() > 1 =>
            {
                let all = self.with_children(entry, on);
                self.turn(all.into(), on)?;
            }
            Action::TurnOff(entries) => self.turn_off(&entries)?,
            Action::CancelTurning(entry) => self.cancel_turning(entry),
            Action::StopTimers(entry) => self.stop_timers(entry),
            Action::AnswerLua { id, yes } => self.answer(id, yes)?,
            Action::AnswerBox { id, button, text } => self.answer_box(id, button, text),
            Action::CheckScript { text, entry } => self.check_script(text, entry),
            Action::CheckLua(text) => self.check_lua(text),
            Action::CancelCheck => self.check = None,
            action @ (Action::RunConsole(_) | Action::CancelConsole | Action::ClearConsole) => {
                return self.console_action(action);
            }
            Action::StudyCode { address, by } => self.study_code(address, by)?,
            Action::CancelStudy => self.study = None,
            Action::FindStart(line) => self.find_start(line)?,
            Action::CancelStart => self.start_search = None,
            Action::Freeze { entry, on: false } => {
                self.frozen.remove(&entry);
                self.scripts_revision += 1;
            }
            // A script that is still searching may give it its address.
            Action::Freeze { entry, on: true } if self.is_turning() && self.address(entry).is_err() => {
                self.turn([entry].into(), true)?;
            }
            Action::Freeze { entry, on: true } => self.hold(entry)?,

            Action::WriteMemory { address, bytes } => self.write_memory(address, bytes)?,
            Action::UndoWrite => {
                let last = self.writes.last().ok_or("nothing was written")?.id;
                self.undo_write(last)?;
            }
            Action::RestoreWrite(id) => self.undo_write(id)?,
            Action::RestoreCode => self.restore_code()?,
            Action::KeepCode => self.writes.retain(|w| !w.in_code),
            Action::SetComment { address, comment, header } => {
                self.refresh_symbols();
                let same = |c: &scry_table::Comment| self.eval_ready(&c.address, 0) == Ok(address);
                let existing = self.table.comments().into_iter().find(same).map(|c| c.node);
                let existing = existing.or_else(|| self.comment_from_before(address));
                self.forget_remark(address);
                let at = describe(address, &self.modules);
                self.table.edit(|e| e.set_comment(existing, &at, &comment, &header));
            }
            Action::SetHeader { comment, text } => {
                let all = self.table.comments();
                let old = all.iter().find(|c| c.node == comment).ok_or("this comment is gone")?;
                self.table.edit(|e| e.set_comment(Some(comment), &old.address, &old.comment, &text));
            }
            Action::FindReferences(target) => self.find_references(target)?,
            Action::ReadGameCode => self.read_game_code()?,
            Action::FindChangedCode(base) => self.find_changed_code(base)?,
            Action::FindCallers(target) => self.find_callers(target)?,
            Action::Watch { address, size, access, name } => self.watch(address, size, access, name)?,
            Action::WatchCallers { line, start } => self.watch_callers(line, start)?,
            Action::ResumeWatch(id) => self.resume_watch(id)?,
            Action::StopWatch(id) => self.stop_watch(id),
            Action::StopWatches => {
                let all: Vec<u64> = self.watches.all.iter().map(|w| w.id).collect();
                all.into_iter().for_each(|id| self.stop_watch(id));
            }
            Action::RemoveWatch(id) => self.remove_watch(id),
            Action::AddBreakpoint { address, size, access, condition } => {
                self.add_breakpoint(address, size, access, &condition)?
            }
            Action::TurnBreakpoint { id, on } => self.turn_breakpoint(id, on)?,
            Action::RemoveBreakpoint(id) => self.remove_breakpoint(id)?,
            Action::SetCondition { id, text } => self.set_condition(id, &text)?,
            Action::SetKind { id, kind } => self.set_kind(id, kind)?,
            Action::Pause => self.start_watcher()?.pause(),
            Action::SetRegister { register, value } => self.set_register(register, value)?,
            Action::SetFloat { register, value } => self.set_float(register, value)?,
            Action::SetFlag { bit, on } => self.set_flag(bit, on)?,
            Action::Continue => self.go_on(),
            Action::SetSpeed(speed) => self.set_speed(speed)?,
            Action::Step(step) => self.step(step)?,
            Action::RunTo(address) => self.run_to(address)?,
            Action::Trace(wish) => self.start_trace(&wish)?,
            Action::CancelTrace => self.cancel_trace(),
            Action::LetGo => {
                self.drop_turns();
                self.console.stop();
                self.end_table_run();
                self.end_all_timers();
                // What its Lua has written by now is put back by a thread that the program must not end without.
                let start = Instant::now();
                while !self.lua_is_home() && start.elapsed() < Duration::from_secs(2) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                self.let_go();
                self.end_speed();
                self.metadata.drop_collector();
            }
            Action::FindPointers { name, target, settings } => self.find_pointers(name, target, settings)?,
            Action::CancelPointers => self.pointers.cancel(),
            Action::ComparePointers(aim) => self.compare_pointers(aim)?,
            Action::UndoPointers => self.pointers.undo(),
            Action::ForgetPointers => self.pointers.forget(),
            Action::SavePointers(path) => self.save_pointers(path)?,
            Action::OpenPointers(path) => self.open_pointers(path)?,
            Action::ListPointers(wish) => self.list_pointers(wish)?,
            Action::AddPointer { like, way } => self.add_pointer(like, &way),

            Action::AddStructure { name } => {
                if name.trim().is_empty() {
                    return Err("a structure needs a name".into());
                }
                if self.find_structure(name.trim()).is_some() {
                    return Err(format!("there is a type called {} already", name.trim()));
                }
                self.table.edit(|e| e.add_structure(name.trim()));
            }
            Action::RenameStructure { structure, name } => self.rename_structure(structure, &name)?,
            Action::EditField { structure, field, change } => self.edit_field(&structure, field, change)?,
            Action::RemoveField(field) => self.remove_field(field),
            Action::EditGlobal { entry, change } => self.edit_global(entry, change)?,
            Action::RemoveGlobal(entry) => self.remove_global(entry),
            Action::ReadMetadata => {
                self.metadata.try_again();
                self.read_metadata()?
            }
            Action::AddClass(class) => self.add_class(&class)?,
            Action::AcceptCollector => self.accept_collector()?,
            Action::AttachCollector => self.attach_collector()?,
            Action::DetachCollector => self.detach_collector(),
            Action::Compile { class, token } => self.compile_method(&class, token)?,
            Action::EditRecords(edits) => self.edit_records(&edits)?,
            Action::Together(actions) => self.together(actions)?,
            Action::RemoveStructure(node) => self.remove_structure(node),
        }
        Ok(())
    }

    fn add_script(&mut self, description: &str, text: &str, place: Place) {
        self.table.edit(|e| {
            let entry = e.add_entry(place, description);
            e.set(entry, "VariableType", Some("Auto Assembler Script"));
            e.set(entry, "AssemblerScript", Some(text));
        });
    }

    /// An error with the name of its entry, as several may fail at once.
    fn about(&self, entry: NodeId, error: String) -> String {
        let name = self.table.description(entry);
        if name.is_empty() { error } else { format!("{name}: {error}") }
    }

    /// Of bits only those that the entry is about.
    fn write_kind(&self, process: &Process, entry: NodeId, at: u64, bytes: &[u8]) -> std::io::Result<()> {
        match self.kind(entry) {
            EntryKind::Value(kind @ ValueType::Bits { .. }, _) => {
                process.write_bits(at, &kind.bit_mask().unwrap_or_default(), bytes)
            }
            _ => process.write(at, bytes),
        }
    }

    fn set_value(&mut self, entry: NodeId, text: &str) -> Result<(), String> {
        let process = self.process()?;
        let EntryKind::Value(kind, style) = self.kind(entry) else { return Err("this has no value".into()) };
        let address = self.address(entry)?;
        let old = process.read_vec(address, kind.size()).unwrap_or_default();
        let bytes = kind.parse(text, style, &old)?;
        let written = self.write_kind(&process, entry, address, &bytes);
        written.map_err(|e| format!("cannot write at {address:X}: {e}"))?;
        if process.is_code(address) {
            self.note_write(address, &old, &bytes);
        }
        if let Some(frozen) = self.frozen.get_mut(&entry) {
            *frozen = bytes;
        }
        Ok(())
    }

    /// One that cannot be written does not stop the others.
    fn write_values(&mut self, addresses: &[u64], kind: ValueType, style: Style, text: &str) -> Result<(), String> {
        let process = self.process()?;
        let (mut failed, mut first) = (0, String::new());
        for &address in addresses {
            let old = process.read_vec(address, kind.size()).unwrap_or_default();
            let bytes = kind.parse(text, style, &old)?;
            if let Err(e) = process.write(address, &bytes) {
                if failed == 0 {
                    first = format!("cannot write at {address:X}: {e}");
                }
                failed += 1;
            }
        }
        match failed {
            0 => Ok(()),
            1 => Err(first),
            _ => Err(format!("{failed} of {} could not be written, the first: {first}", addresses.len())),
        }
    }

    fn hold(&mut self, entry: NodeId) -> Result<(), String> {
        self.try_hold(entry).map_err(|e| self.about(entry, e))
    }

    fn try_hold(&mut self, entry: NodeId) -> Result<(), String> {
        let process = self.process()?;
        let kind = match self.kind(entry) {
            EntryKind::Value(kind, _) => kind,
            _ => return Err("this has no value to freeze".into()),
        };
        let address = self.address(entry)?;
        let bytes = process.read_vec(address, kind.size());
        self.frozen.insert(entry, bytes.ok_or_else(|| format!("cannot read {address:X}"))?);
        Ok(())
    }

    // --- Process --------------------------------------------------------------

    /// The game that is attached to.
    pub fn game(&self) -> Option<&Arc<Process>> {
        self.process.as_ref()
    }

    fn process(&self) -> Result<Arc<Process>, String> {
        self.process.clone().ok_or_else(|| "attach to a game first".into())
    }

    fn attach(&mut self, pid: u32) -> Result<(), String> {
        let process = Process::open(pid).map_err(|e| match e.raw_os_error() {
            Some(5) => "Windows refused access: try running Scry as administrator".to_string(),
            _ => format!("cannot attach: {e}"),
        })?;
        self.detach();
        self.modules = Arc::new(process.modules().unwrap_or_default());
        self.say(format!("Attached to {}", process.name), false);
        let is_64 = process.is_64;
        let process = Arc::new(process);
        let hidden = self.hide_names.clone();
        self.library_names = Arc::new(Symbols::new(process.clone(), is_64, self.modules.clone(), hidden));
        self.process = Some(process);
        self.find_speed();
        self.find_metadata();
        Ok(())
    }

    fn detach(&mut self) {
        if let Some(run) = &mut self.table_run {
            let assembled = std::mem::take(&mut run.assembled);
            self.put_back_table(assembled);
        }
        self.cancel_scan();
        // Addresses of a process that is gone mean nothing in the next one.
        self.scan = ScanState::default();
        if let Some(running) = &self.references.running {
            running.progress.cancel.store(true, Relaxed);
        }
        self.references = References::default();
        self.changed_code.cancel();
        self.changed_code = ChangedCode::default();
        self.callers.cancel();
        self.callers = Callers { revision: self.callers.revision + 1, ..Callers::default() };
        self.code.stop();
        self.code = Default::default();
        self.game_code = Default::default();
        self.watches = Watches::default();
        self.breakpoints = Breakpoints::default();
        self.trace = None;
        // What it found is for the next run.
        self.pointers.cancel();
        self.end_speed();
        self.metadata.forget();
        self.process = None;
        self.modules = Default::default();
        self.library_names = Default::default();
        self.drop_turns();
        self.console.stop();
        self.end_all_timers();
        self.frozen.clear();
        self.active_groups.clear();
        self.check = None;
        self.study = None;
        self.start_search = None;
        self.scripts.clear();
        self.scripts_revision += 1;
        self.registered.clear();
        self.consent.memory = Default::default();
        self.consent.running = Default::default();
        self.writes.clear();
        self.process_revision += 1;
    }

    /// Everything that goes on by itself. Called about 20 times a second.
    pub fn tick(&mut self) {
        self.poll();
        self.tick_debugger();
        self.ai_forget_turned();
        if self.checked.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            self.checked = Some(Instant::now());
            self.check_process();
            self.look_after_metadata();
        }
        self.tick_table_script();
        let Some(process) = self.process.clone() else { return };
        for entry in self.frozen.keys().copied().collect::<Vec<_>>() {
            // A pointer may lead nowhere for a while, during loading for instance.
            if let Ok(address) = self.address(entry) {
                let _ = self.write_kind(&process, entry, address, &self.frozen[&entry]);
            }
        }
    }

    fn check_process(&mut self) {
        match self.process.clone() {
            Some(process) if !process.is_alive() => {
                self.detach();
                self.say(format!("{} has ended", process.name), false);
            }
            Some(process) => {
                if let Ok(modules) = process.modules()
                    && modules != *self.modules
                {
                    self.modules = Arc::new(modules);
                    self.library_names = Arc::new(self.library_names.with_modules(self.modules.clone()));
                    self.process_revision += 1;
                }
            }
            None => {}
        }
    }

    /// Collects what background work has finished.
    pub fn poll(&mut self) {
        self.poll_changed_code();
        self.poll_game_code();
        if let Some(running) = &self.scan.running {
            match running.result.try_recv() {
                Ok(result) => {
                    self.scan.running = None;
                    self.scan.took = self.scan.started.map_or(Duration::ZERO, |s| s.elapsed());
                    match result {
                        Ok(results) => {
                            let results = Arc::new(results);
                            self.scan.first.get_or_insert_with(|| results.clone());
                            self.scan.replace(results);
                        }
                        Err(e) => {
                            self.scan.error = Some(e.clone());
                            self.say(format!("Scan: {e}"), true);
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.scan.running = None;
                    self.scan.error = Some("the scan stopped unexpectedly".into());
                    self.say("the scan stopped unexpectedly", true);
                }
            }
        }
        if let Some(running) = &self.references.running {
            match running.result.try_recv() {
                Ok(found) => {
                    self.references.found = found;
                    self.references.running = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.references.running = None,
            }
        }
        if let Some(running) = &self.callers.running {
            match running.result.try_recv() {
                Err(TryRecvError::Empty) => {}
                answer => {
                    self.callers.found = answer.unwrap_or_default();
                    self.callers.running = None;
                    self.callers.revision += 1;
                }
            }
        }
        self.poll_pointers();
        self.poll_scripts();
        self.poll_study();
        self.poll_start();
        self.poll_metadata();
        self.poll_hotkeys();
    }

    // --- Scans ------------------------------------------------------------------

    fn start_scan(
        &mut self,
        options: Options,
        test: Test,
        previous: Option<Arc<Results>>,
        against: Option<Arc<Results>>,
    ) -> Result<(), String> {
        if self.scan.running.is_some() {
            return Err("a scan is already running".into());
        }
        let process = self.process()?;
        test.check(&options)?;
        let progress = Arc::new(Progress::default());
        let (send, result) = channel();
        let shared = progress.clone();
        if previous.is_none() {
            self.scan = ScanState::default();
        }
        self.scan.is_ai = false;
        self.scan.error = None;
        self.scan.started = Some(Instant::now());
        self.scan.running = Some(Running { result, progress });
        std::thread::spawn(move || {
            let found = match (&previous, &against) {
                (Some(previous), Some(against)) => scan_against(&process, &test, previous, against, &shared),
                _ => scan(&process, &options, &test, previous.as_ref(), &shared),
            };
            let _ = send.send(found);
        });
        Ok(())
    }

    fn cancel_scan(&mut self) {
        if let Some(running) = &self.scan.running {
            running.progress.cancel.store(true, Relaxed);
        }
    }

    fn find_references(&mut self, target: u64) -> Result<(), String> {
        let process = self.process()?;
        if let Some(running) = &self.references.running {
            running.progress.cancel.store(true, Relaxed);
        }
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (send, result) = channel();
        self.references = References { target, found: Vec::new(), running: Some(Running { result, progress }) };
        let (modules, code) = (self.modules.clone(), self.code.clone());
        std::thread::spawn(move || {
            let regions = process.regions();
            let stop = || shared.cancel.load(Relaxed);
            let _ = send.send(code.references(&*process, &modules, &regions, process.is_64, target, &stop));
        });
        Ok(())
    }

    fn find_callers(&mut self, target: u64) -> Result<(), String> {
        let process = self.process()?;
        self.callers.cancel();
        let progress = Arc::new(Progress::default());
        let (shared, modules) = (progress.clone(), self.modules.clone());
        let compiled = self.metadata.compiled.clone();
        let (send, result) = channel();
        let (running, revision) = (Some(Running { result, progress }), self.callers.revision + 1);
        self.callers = Callers { target, found: Vec::new(), revision, running };
        let code = self.code.clone();
        std::thread::spawn(move || {
            let regions = process.regions();
            let stop = || shared.cancel.load(Relaxed);
            let found = code.references(&*process, &modules, &regions, process.is_64, target, &stop);
            let _ = send.send(callers_among(found, &*process, &modules, Some(&compiled), process.is_64, target, &stop));
        });
        Ok(())
    }

    // --- Table ------------------------------------------------------------------

    fn use_table(&mut self, table: Table, on_disk: Option<String>) {
        self.table = table;
        self.ai.tables += 1;
        self.on_disk = on_disk;
        self.frozen.clear();
        self.active_groups.clear();
        self.turns.clear();
        self.end_table_run();
        self.end_all_timers();
        if !self.scripts.is_empty() {
            let text = format!("{} scripts of the last table stay on until the game ends", self.scripts.len());
            self.say(text, false);
            self.scripts.clear();
            self.scripts_revision += 1;
        }
        self.symbols_revision = None;
        self.hotkeys.forget();
        self.start_table_script();
    }

    /// What the table itself says about an address goes before what its script said.
    fn forget_remark(&mut self, address: u64) {
        if let Some(script) = &mut self.table_script {
            script.forget_remark(address);
            self.names_revision += 1;
        }
    }

    /// Lets those go that are somewhere else now: what was frozen belongs to the old place.
    fn let_go_moved(&mut self, held: Vec<(NodeId, EntryChange)>) {
        let now = self.places_held();
        for (entry, was) in held {
            if now.iter().any(|(e, is)| *e == entry && *is != was) {
                self.frozen.remove(&entry);
            }
        }
    }

    /// Forgets frozen entries that were removed, and does not go on turning them on or off.
    fn drop_missing(&mut self) {
        let doc = self.table.doc();
        self.frozen.retain(|entry, _| doc.attached(*entry));
        self.active_groups.retain(|entry| doc.attached(*entry));
        let turning = self.turns.iter().flat_map(|t| &t.entries).copied();
        let gone: Vec<NodeId> = turning.filter(|e| !doc.attached(*e)).collect();
        gone.into_iter().for_each(|entry| self.cancel_turning(entry));
        self.end_lost_timers();
    }

    fn save(&mut self, path: PathBuf, overwrite: bool) -> Result<(), String> {
        let same_file = self.table.path.as_ref() == Some(&path);
        if same_file && !overwrite && std::fs::read_to_string(&path).ok() != self.on_disk {
            return Err(CHANGED_ON_DISK.into());
        }
        self.table.save(&path).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
        self.on_disk = Some(self.table.to_xml());
        self.say(format!("Saved {}", path.display()), false);
        Ok(())
    }

    /// Entries as text for the clipboard. The original can paste them too.
    pub fn copy(&self, entries: &[NodeId]) -> String {
        copy_entries(&self.table, entries)
    }
}

fn set_length(edit: &mut scry_table::Edit, entry: NodeId, var_type: &str, length: Option<usize>) {
    let length = length.unwrap_or(16).to_string();
    let text = var_type == "String";
    let bytes = var_type == "Array of byte";
    edit.set(entry, "Length", text.then_some(&*length));
    edit.set(entry, "Unicode", text.then_some("0"));
    edit.set(entry, "CodePage", text.then_some("0"));
    edit.set(entry, "ZeroTerminate", text.then_some("1"));
    edit.set(entry, "ByteLength", bytes.then_some(&*length));
    let bits = var_type == "Binary";
    edit.set(entry, "BitStart", bits.then_some("0"));
    edit.set(entry, "BitLength", bits.then_some("1"));
    if bits {
        edit.set(entry, "ShowAsBinary", Some("0"));
    }
}

impl Session {
    pub fn can_undo_write(&self) -> bool {
        !self.writes.is_empty()
    }

    /// Evaluates an address expression with the table's symbols.
    /// How an address is shown: by name where it has one and names are wanted, else `game.exe+1A2B`. For what is
    /// stored in a table or a script use [`describe`], which other programs read.
    pub fn place(&self, address: u64) -> String {
        let name = self.library_names.is_shown().then(|| self.library_names.name(address)).flatten();
        name.unwrap_or_else(|| describe(address, &self.modules).replace('"', ""))
    }

    /// A disassembler of the game's code, to be read by a person.
    pub fn disassembler(&self, is_64: bool) -> Disassembler {
        Disassembler::new(is_64, self.modules.clone()).named(self.library_names.clone())
    }

    pub fn eval(&mut self, text: &str) -> Result<u64, String> {
        self.refresh_symbols();
        self.eval_ready(text, 0)
    }

    fn refresh_symbols(&mut self) {
        if self.symbols_revision != Some(self.table.revision()) {
            self.symbols = self.table.symbols().into_iter().map(|(n, a)| (n.to_lowercase(), a)).collect();
            self.symbols_revision = Some(self.table.revision());
        }
    }

    fn eval_ready(&self, text: &str, depth: u32) -> Result<u64, String> {
        let why = RefCell::new(None);
        let result = self.with_context_saying(depth, &why, |c| c.eval(text));
        // It knows more than that the name is unknown.
        result.map_err(|e| why.into_inner().or_else(|| self.metadata.cannot_know(&e)).unwrap_or(e))
    }

    fn with_context<R>(&self, depth: u32, work: impl FnOnce(&Context) -> R) -> R {
        self.with_context_saying(depth, &RefCell::new(None), work)
    }

    /// `why`: what is wrong with a name that the game has, but that leads nowhere now.
    fn with_context_saying<R>(&self, depth: u32, why: &RefCell<Option<String>>, work: impl FnOnce(&Context) -> R) -> R {
        // A symbol may be defined through another one, but not through itself.
        let symbol = |name: &str| {
            if let Some(at) = self.registered.get(&name.to_lowercase()) {
                return Some(*at);
            }
            if let Some(at) = self.table_script.as_ref().and_then(|t| t.name(&name.to_lowercase())) {
                return Some(at);
            }
            if let Some(text) = self.symbols.get(&name.to_lowercase()).filter(|_| depth < 8) {
                return self.eval_ready(text, depth + 1).ok();
            }
            self.library_names.find(name).or_else(|| self.static_field(name, why))
        };
        struct Nothing;
        impl Memory for Nothing {
            fn read(&self, _: u64, _: &mut [u8]) -> bool {
                false
            }
        }
        let memory: &dyn Memory = match &self.process {
            Some(process) => &**process,
            None => &Nothing,
        };
        let pointer_size = self.process.as_ref().map_or(8, |p| p.pointer_size());
        work(&Context { memory, modules: &self.modules, pointer_size, symbol: &symbol })
    }
}
