//! Finds the code that writes to or reads from places while the game runs.
//!
//! The processor itself watches the places (debug registers 0 to 3 of every thread). It reports to
//! a debugger only, so we are one for as long as a [`Watcher`] lives. Windows allows a game one
//! debugger: all watches of a game share it. So do breakpoints, which are watches that stop the game: `stop.rs`.

mod callers;
mod hidden;
mod kept;
mod plant;
mod stop;
mod trace;
mod veh;

pub use callers::{Caller, Entered, MOST_WAYS, Way};
use stop::Came;
pub use stop::{Flow, INSTRUCTION, Step, Stop, Why};

use crate::Memory;
use crate::code::{MemoryUse, instruction_before};
use crate::condition::Condition;
use crate::moment::{Moment, touched};
use crate::process::Process;
use crate::trace::Trace;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Error;
use std::mem::zeroed;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Threading::{ResumeThread, SuspendThread};

/// Who the processor's reports go to, as the original's debugger method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// We are the game's debugger.
    #[default]
    Windows,
    /// A handler of ours in the game: `veh.rs`.
    Veh,
}

/// Whether some threads of a game keep their reports from debuggers, as some games do.
pub fn hides_threads(process: &Process) -> bool {
    hidden::count(process).0 > 0
}

/// How many places the processor watches at once.
pub const SLOTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Writes,
    Reads,
    Any,
    /// The other way round: the address is that of an instruction, and what it gets to is found.
    Code,
    /// The address is that of the first line of a function, and who calls it is found.
    Callers,
}

impl Access {
    /// Whether the address is that of an instruction, which reports before it runs.
    pub fn is_code(self) -> bool {
        matches!(self, Access::Code | Access::Callers)
    }
}

/// How a place is watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// By one of the few places of the processor.
    Hardware,
    /// By a changed byte in the game's code: only for instructions, but without limit.
    Software,
}

/// One instruction that got to the place. For [`Access::Code`] one place that the instruction got to. For
/// [`Access::Callers`] one call, or 0 for all times that nobody called.
#[derive(Clone, Debug)]
pub struct Hit {
    pub address: u64,
    pub does: MemoryUse,
    pub count: u64,
    /// The latest time.
    pub last: Arc<Moment>,
}

/// One value that is or was watched. What was found stays when it is stopped.
pub struct Watch {
    pub address: u64,
    pub access: Access,
    /// The game stops there. For [`Access::Code`] it counts how often the instruction was reached, not what it uses.
    pub stops: bool,
    /// It only stops when this holds.
    condition: Mutex<Option<Condition>>,
    /// What was asked for. Otherwise it is whatever there is room for.
    wish: Mutex<Option<Kind>>,
    in_code: AtomicBool,
    /// What each slot of the processor watches.
    pieces: Vec<(u64, usize)>,
    running: AtomicBool,
    hits: Mutex<Vec<Hit>>,
    /// For [`Access::Callers`], one for each hit. Locked after `hits`.
    callers: Mutex<Vec<Caller>>,
    /// Since when it is measured how long the game stands still for this, and for how long it has.
    load: Mutex<Option<(Instant, Duration)>>,
    too_much: AtomicBool,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Watch {
    pub fn new(address: u64, size: usize, access: Access, pointer_size: usize) -> Arc<Watch> {
        let pieces = match access {
            Access::Code | Access::Callers => vec![(address, 1)],
            _ => pieces(address, size, pointer_size),
        };
        Arc::new(Watch {
            address,
            access,
            stops: false,
            condition: Mutex::default(),
            wish: Mutex::default(),
            in_code: AtomicBool::new(false),
            pieces,
            running: AtomicBool::new(false),
            hits: Default::default(),
            callers: Default::default(),
            load: Default::default(),
            too_much: AtomicBool::new(false),
        })
    }

    /// A breakpoint: for [`Access::Code`] right before the instruction, else right after the value was used.
    pub fn stop_at(address: u64, size: usize, access: Access, pointer_size: usize) -> Arc<Watch> {
        let mut watch = Watch::new(address, size, access, pointer_size);
        if let Some(watch) = Arc::get_mut(&mut watch) {
            watch.stops = true;
        }
        watch
    }

    /// In the order they were found.
    pub fn hits(&self) -> Vec<Hit> {
        locked(&self.hits).clone()
    }

    pub fn count(&self) -> u64 {
        locked(&self.hits).iter().map(|h| h.count).sum()
    }

    /// How many different ones were found.
    pub fn found(&self) -> usize {
        locked(&self.hits).len()
    }

    /// In bytes. For code 1.
    pub fn size(&self) -> usize {
        self.pieces.iter().map(|p| p.1).sum()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Relaxed)
    }

    /// How many slots it takes while it runs.
    pub fn slots(&self) -> usize {
        if self.is_in_code() { 0 } else { self.pieces.len() }
    }

    fn is_in_code(&self) -> bool {
        self.in_code.load(Relaxed)
    }

    /// What it is while it runs, or else what it starts as.
    pub fn kind(&self) -> Kind {
        if !self.is_running()
            && let Some(wish) = *locked(&self.wish)
        {
            return wish;
        }
        if self.is_in_code() { Kind::Software } else { Kind::Hardware }
    }

    /// For when it starts.
    pub fn set_wish(&self, kind: Kind) {
        *locked(&self.wish) = Some(kind);
    }

    /// Whether it can start with so many slots in use.
    pub fn fits(&self, used: usize) -> bool {
        let needs_slot = !self.access.is_code() || *locked(&self.wish) == Some(Kind::Hardware);
        !needs_slot || used + self.pieces.len() <= SLOTS
    }

    pub fn condition(&self) -> Option<Condition> {
        locked(&self.condition).clone()
    }

    pub fn set_condition(&self, condition: Option<Condition>) {
        *locked(&self.condition) = condition;
    }
}

fn no_room() -> String {
    format!("the processor watches only {SLOTS} places at once: stop another one first")
}

/// How many slots a value would take.
pub fn slots_for(address: u64, size: usize, pointer_size: usize) -> usize {
    pieces(address, size, pointer_size).len()
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    done: AtomicBool,
    wanted: Mutex<Vec<Arc<Watch>>>,
    /// Goes up when `wanted` changes.
    revision: AtomicU64,
    /// The one that the debugger has caught up with.
    settled: AtomicU64,
    /// How many commands there were, and how many of them were carried out.
    sent: AtomicU64,
    obeyed: AtomicU64,
    flow: Mutex<Flow>,
    /// What went wrong by itself.
    problem: Mutex<Option<String>>,
    /// What went wrong with something the user asked for.
    refused: Mutex<Option<String>>,
    /// Some threads of the game hide from debuggers.
    hides: AtomicBool,
    /// Reports are caught in the game.
    veh: AtomicBool,
    /// The latest one.
    trace: Mutex<Option<Arc<Trace>>>,
    /// What each place of the processor is used for.
    placed: Mutex<[Option<Arc<Watch>>; SLOTS]>,
}

impl Shared {
    /// Finds room for one more among the others: a place of the processor, or for an instruction the code itself.
    fn make_room(&self, process: &Process, others: &[Arc<Watch>], watch: &Watch) -> bool {
        if watch.access.is_code() && *locked(&watch.wish) == Some(Kind::Software) && self.hides.load(Relaxed) {
            return false;
        }
        let has_room = used(others) + watch.pieces.len() <= SLOTS;
        let in_code = match *locked(&watch.wish) {
            Some(kind) => kind == Kind::Software,
            None => !has_room,
        };
        let in_code =
            in_code && watch.access.is_code() && !self.hides.load(Relaxed) && plant::can_plant(process, watch.address);
        if has_room || in_code {
            watch.in_code.store(in_code, Relaxed);
        }
        has_room || in_code
    }

    /// Why there was no room.
    fn refusal(&self, watch: &Watch) -> String {
        match watch.access.is_code() && self.hides.load(Relaxed) {
            true => hidden::IN_CODE.into(),
            false => no_room(),
        }
    }
}

fn used(wanted: &[Arc<Watch>]) -> usize {
    wanted.iter().map(|w| w.slots()).sum()
}

/// The debugger of one game. Dropping it lets go of the game.
pub struct Watcher {
    process: Arc<Process>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    commands: Sender<stop::Command>,
}

impl Watcher {
    pub fn start(process: Arc<Process>) -> Result<Watcher, String> {
        Watcher::start_with(process, Method::Windows)
    }

    pub fn start_with(process: Arc<Process>, method: Method) -> Result<Watcher, String> {
        let handler = match method {
            Method::Windows => None,
            Method::Veh => Some(veh::Veh::install(&process)?),
        };
        let shared = Arc::new(Shared::default());
        let (send, ready) = channel();
        let theirs = shared.clone();
        let ours = process.clone();
        let (commands, received) = channel();
        let (hidden, all) = hidden::count(&ours);
        shared.veh.store(method == Method::Veh, Relaxed);
        if hidden > 0 && method == Method::Windows {
            shared.hides.store(true, Relaxed);
            *locked(&shared.problem) = Some(format!(
                "{hidden} of the game's {all} threads hide from debuggers: what they do cannot be seen, only that of the others. The VEH debugger sees them: choose it under Edit, Debugger."
            ));
        }
        // Windows wants one and the same thread to do all of it.
        let thread = std::thread::spawn(move || {
            Debugger {
                process,
                shared: &theirs,
                revision: 0,
                slots: Default::default(),
                touched: handler.as_ref().map_or(0, veh::Veh::ours),
                threads: HashMap::new(),
                hidden: HashMap::new(),
                looked: None,
                pending: HashMap::new(),
                changed: None,
                compared: None,
                set_again: HashMap::new(),
                placed: HashSet::new(),
                known: HashMap::new(),
                held: None,
                way: None,
                trapped: HashSet::new(),
                owed: HashMap::new(),
                looked_back: None,
                pushing: HashMap::new(),
                leaves: false,
                planted: HashSet::new(),
                once_planted: HashSet::new(),
                pass: None,
                charged: Vec::new(),
                pace: callers::Pace::default(),
                tracer: None,
                veh: handler,
                waiting: None,
                deferred: VecDeque::new(),
                tracing: None,
                trace_place: None,
            }
            .run(&send, &received);
            theirs.done.store(true, Relaxed);
            theirs.end_trace();
            for watch in locked(&theirs.wanted).drain(..) {
                watch.running.store(false, Relaxed);
            }
            *locked(&theirs.flow) = Flow::Runs;
        });
        let watcher = Watcher { process: ours, shared, thread: Some(thread), commands };
        ready.recv().map_err(|_| "the debugger stopped unexpectedly")??;
        Ok(watcher)
    }

    pub fn method(&self) -> Method {
        if self.shared.veh.load(Relaxed) { Method::Veh } else { Method::Windows }
    }

    /// Slots in use.
    pub fn used(&self) -> usize {
        used(&locked(&self.shared.wanted))
    }

    /// Nothing to watch or to stop at.
    pub fn is_idle(&self) -> bool {
        locked(&self.shared.wanted).is_empty() && !self.shared.is_tracing()
    }

    /// Starts a watch, or goes on with one that was stopped.
    pub fn add(&self, watch: &Arc<Watch>) -> Result<(), String> {
        let mut wanted = locked(&self.shared.wanted);
        if self.shared.done.load(Relaxed) {
            return Err("the game has ended".into());
        }
        if wanted.iter().any(|w| Arc::ptr_eq(w, watch)) {
            return Ok(());
        }
        if !self.shared.make_room(&self.process, &wanted, watch) {
            return Err(self.shared.refusal(watch));
        }
        watch.forget_load();
        watch.running.store(true, Relaxed);
        wanted.push(watch.clone());
        self.shared.revision.fetch_add(1, Relaxed);
        Ok(())
    }

    pub fn remove(&self, watch: &Arc<Watch>) {
        watch.running.store(false, Relaxed);
        locked(&self.shared.wanted).retain(|w| !Arc::ptr_eq(w, watch));
        self.shared.revision.fetch_add(1, Relaxed);
    }

    /// Makes it one kind or the other, also while it runs.
    pub fn set_kind(&self, watch: &Arc<Watch>, kind: Kind) -> Result<(), String> {
        let wanted = locked(&self.shared.wanted);
        let old = locked(&watch.wish).replace(kind);
        if !wanted.iter().any(|w| Arc::ptr_eq(w, watch)) {
            return Ok(());
        }
        let others: Vec<Arc<Watch>> = wanted.iter().filter(|w| !Arc::ptr_eq(w, watch)).cloned().collect();
        if !self.shared.make_room(&self.process, &others, watch) {
            *locked(&watch.wish) = old;
            return Err(self.shared.refusal(watch));
        }
        self.shared.revision.fetch_add(1, Relaxed);
        Ok(())
    }

    /// Whether what was added or removed last counts in the game already. Until then it may miss something.
    pub fn is_settled(&self) -> bool {
        self.shared.settled.load(Relaxed) == self.shared.revision.load(Relaxed) || self.shared.done.load(Relaxed)
    }

    /// What each place of the processor is used for.
    pub fn placed(&self) -> [Option<Arc<Watch>>; SLOTS] {
        let is_there = |w: &Arc<Watch>| w.is_running() && !w.is_in_code();
        locked(&self.shared.placed).clone().map(|w| w.filter(is_there))
    }

    /// False once the game has ended.
    pub fn is_running(&self) -> bool {
        !self.shared.done.load(Relaxed)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The processor watches 1, 2, 4 or 8 bytes, and only from a multiple of that.
fn watched_bytes(address: u64, size: usize, most: usize) -> usize {
    let fits = |len: &usize| *len <= size.max(1) && *len <= most && address.is_multiple_of(*len as u64);
    [8, 4, 2, 1].into_iter().find(fits).unwrap_or(1)
}

/// A value that does not fit in one slot gets two. Of a longer one, such as text, only the start is
/// watched: whoever changes it nearly always gets there.
fn pieces(address: u64, size: usize, most: usize) -> Vec<(u64, usize)> {
    let first = watched_bytes(address, size, most);
    let mut out = vec![(address, first)];
    if first < size && size <= 2 * most {
        let next = address + first as u64;
        out.push((next, watched_bytes(next, size - first, most)));
    }
    out
}

/// Windows wants it on a multiple of 16.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

struct State {
    /// Which of our slots reported.
    slots: u8,
    moment: Moment,
}

#[derive(Clone)]
struct Slot {
    watch: Arc<Watch>,
    address: u64,
    len: usize,
}

type Slots = [Option<Slot>; SLOTS];

struct Debugger<'a> {
    process: Arc<Process>,
    shared: &'a Shared,
    revision: u64,
    slots: Slots,
    /// The slots we have ever used. The game may use the others itself.
    touched: u8,
    threads: HashMap<u32, isize>,
    /// Threads that nothing may be set in. With a time: new ones, that may still hide.
    hidden: HashMap<u32, Option<Instant>>,
    looked: Option<Instant>,
    /// Reports that were on their way while the slots changed: which slots, and whose they were.
    pending: HashMap<u32, (u8, Slots)>,
    /// When the slots last changed.
    changed: Option<Instant>,
    /// When the slots of the threads were last compared with what they should be.
    compared: Option<Instant>,
    /// When the slots of a thread last had to be put right.
    set_again: HashMap<u32, Instant>,
    /// All addresses that were ever set as places of the processor.
    placed: HashSet<u64>,
    /// By watch and where the thread was afterwards, or the place that watched code used: its place among
    /// the hits, if it is one.
    known: HashMap<(usize, u64), Option<usize>>,
    /// Where the game is stopped: the report of that thread still waits for its answer.
    held: Option<Stop>,
    way: Option<stop::Way>,
    /// Threads that will report after their next instruction because we asked for it.
    trapped: HashSet<u32>,
    /// Those that are no longer asked to, but may yet: `kept.rs`. And since when.
    owed: HashMap<u32, Instant>,
    /// When those were last looked at.
    looked_back: Option<Instant>,
    /// Those of them whose instruction puts the flags on the stack.
    pushing: HashMap<u32, u64>,
    /// Letting go of the game: nothing stops it any more.
    leaves: bool,
    /// Where breakpoints are in the code.
    planted: HashSet<u64>,
    /// Also those from before: a thread may have met one just before it was taken out.
    once_planted: HashSet<u64>,
    /// A thread is on its way past one of them.
    pass: Option<plant::Pass>,
    /// Watches on callers that the latest report was for. They turn themselves off when that takes too long.
    charged: Vec<Arc<Watch>>,
    pace: callers::Pace,
    /// Works out the calls that led to a function, once one is watched.
    tracer: Option<SyncSender<callers::Job>>,
    /// Instead of being the game's debugger.
    veh: Option<veh::Veh>,
    /// The report of the handler that is being dealt with, or that the game is stopped at.
    waiting: Option<Waiting>,
    /// Others that wait for their turn.
    deferred: VecDeque<veh::Report>,
    tracing: Option<trace::Tracing>,
    /// In the thread that is traced, the slot at 0 is at another address: where it is to report next.
    trace_place: Option<(u32, u64)>,
}

/// A thread that waits in the handler. All others stand still meanwhile, as under a debugger.
struct Waiting {
    report: veh::Report,
    /// Its registers, as it will go on with them.
    context: RefCell<Vec<u8>>,
    frozen: Vec<u32>,
}

/// Of a 32-bit program, as its 64-bit side reports them.
const WOW_BREAKPOINT: i32 = 0x4000_001F;
const WOW_SINGLE_STEP: i32 = 0x4000_001E;
/// In the flags: go on with the instruction here without reporting it again.
const RESUME: u32 = 1 << 16;
const DEBUG_64: u32 = CONTEXT_DEBUG_REGISTERS_AMD64;
const DEBUG_32: u32 = WOW64_CONTEXT_DEBUG_REGISTERS;
/// Places kept of one instruction. Some go through all of the game's memory.
pub const MOST_PLACES: usize = 4096;
/// For what threads still have to say while we let go of a game.
const PATIENCE: Duration = Duration::from_millis(500);
/// Copied from the top of the stack at every hit.
const STACK: usize = 4096;

impl Debugger<'_> {
    fn run(mut self, ready: &Sender<Result<(), String>>, commands: &Receiver<stop::Command>) {
        if self.veh.is_some() {
            let _ = ready.send(Ok(()));
            return self.run_veh(commands);
        }
        let pid = self.process.pid;
        unsafe {
            if DebugActiveProcess(pid) == 0 {
                let error = Error::last_os_error();
                let _ = ready.send(Err(match error.raw_os_error() {
                    Some(5) => {
                        "Windows refused: another debugger may be at this game already, or it protects itself. The VEH debugger may \
                         work: choose it under Edit, Debugger"
                            .into()
                    }
                    _ => format!("cannot watch this game: {error}"),
                }));
                return;
            }
            // The game goes on when we end, however we end.
            DebugSetProcessKillOnExit(0);
            let _ = ready.send(Ok(()));
            let mut greetings = Vec::new();
            while !self.shared.stop.load(Relaxed) {
                self.look_for_hidden();
                self.settle();
                self.keep_slots();
                self.take_back_steps();
                self.obey(commands);
                self.tend_trace();
                if self.held.is_some() {
                    continue;
                }
                let mut event: DEBUG_EVENT = zeroed();
                let patience = if self.pass.is_some() { 10 } else { 50 };
                if WaitForDebugEvent(&mut event, patience) == 0 {
                    self.hurry_pass();
                } else if !self.answer(&event, &mut greetings) {
                    return;
                }
            }
            self.leaves = true;
            self.end_trace(crate::trace::End::LetGo);
            self.end_way();
            self.end_pass();
            self.plant(&[]);
            self.change(&[]);
            self.end_steps();
            self.release(false);
            // What a thread has reported by now needs an answer, or the game would end on it.
            let left = Instant::now();
            let (mut reported, mut since) = (left, 0);
            // Not for ever: a game may keep saying things, such as exceptions of its own. Much longer for a thread that
            // has met one of our places and has yet to say so: on a busy computer that takes a while.
            while left.elapsed() < if self.is_awaited() { PATIENCE * 10 } else { PATIENCE } {
                self.keep_slots();
                let mut event: DEBUG_EVENT = zeroed();
                let is_quiet = WaitForDebugEvent(&mut event, 20) == 0;
                if !is_quiet {
                    let code = event.u.Exception.ExceptionRecord.ExceptionCode;
                    let is_mark =
                        [EXCEPTION_SINGLE_STEP, WOW_SINGLE_STEP, EXCEPTION_BREAKPOINT, WOW_BREAKPOINT].contains(&code);
                    (reported, since) = match event.dwDebugEventCode {
                        EXCEPTION_DEBUG_EVENT if is_mark => (Instant::now(), 0),
                        _ => (reported, since + 1),
                    };
                    if !self.answer(&event, &mut greetings) {
                        return;
                    }
                }
                // Some games start and end threads all the time, or handle exceptions of their own. Each thread waits with one thing to say, and they
                // come in order: after so many others no report can be left that was there before.
                let is_over = since > self.threads.len() && reported.elapsed() > Duration::from_millis(20);
                if (is_quiet || is_over) && self.is_clean() {
                    break;
                }
            }
            DebugActiveProcessStop(pid);
        }
    }

    /// Threads that were to report after their next instruction no longer have to.
    fn end_steps(&mut self) {
        for id in std::mem::take(&mut self.trapped) {
            // One that runs would do again what it did while its registers were read and written.
            let thread = self.threads.get(&id).map(|t| *t as HANDLE);
            let is_held = thread.is_some_and(|thread| unsafe { SuspendThread(thread) } != u32::MAX);
            // Without the mark it has reported already, or something failed there.
            if !thread.is_some_and(|thread| is_held && self.take_mark(thread)) {
                self.owe_step(id);
                if let Some(at) = self.pushing.remove(&id) {
                    self.clean_pushed_flags(at);
                }
            }
            self.set_flags(id, 0, false);
            if let Some(thread) = thread.filter(|_| is_held) {
                unsafe { ResumeThread(thread) };
            }
        }
    }

    /// A thread has run into something. What to answer it, or nothing where the game stops.
    unsafe fn exception(&mut self, id: u32, record: &EXCEPTION_RECORD, greetings: &mut Vec<i32>) -> Option<NTSTATUS> {
        let (code, at) = (record.ExceptionCode, record.ExceptionAddress as u64);
        let thread = self.threads.get(&id).map(|t| *t as HANDLE);
        let is_step = code == EXCEPTION_SINGLE_STEP || code == WOW_SINGLE_STEP;
        let is_int3 = code == EXCEPTION_BREAKPOINT || code == WOW_BREAKPOINT;
        let passed = if self.is_passing(id) { self.end_pass() } else { None };
        // Windows greets a new debugger with a breakpoint. All others are the game's own.
        let is_greeting = is_int3 && !greetings.contains(&code);
        if is_int3 && self.is_ours(at) && thread.is_some() {
            // The instruction itself is still to come.
            self.set_register(id, INSTRUCTION, at);
            if self.is_planted(at)
                && let Some(thread) = thread
                && let Some(mut state) = self.report(thread, id, false)
            {
                state.moment.ip = at;
                if self.arrive(0, &Slots::default(), state.moment, Came::Planted) {
                    return None;
                }
                // Not when a step went on from here: that has set them.
                if self.is_planted(at) && self.pass.is_none() {
                    self.set_flags(id, at, false);
                }
            }
        } else if is_greeting {
            greetings.push(code);
        } else if is_step
            && let Some(thread) = thread
            && let earlier = self.pending.remove(&id)
            && let is_asked = (self.trapped.remove(&id) || self.leaves && self.owed.remove(&id).is_some())
            && let stepped = (is_asked && passed.is_none_or(|p| p.0))
            && let Some(state) = self.report(thread, id, earlier.is_some() || stepped)
        {
            // A step that ends at a watched instruction has got there: it does not report once more.
            let here = if stepped { self.code_slots(id, state.moment.ip) } else { 0 };
            let (slots, owners) = match earlier {
                Some((slots, owners)) => (slots, owners),
                None => (state.slots | here, self.slots.clone()),
            };
            // Should a mark have been lost after all, the game must not get the report: it would end.
            let is_fresh = |at: &Instant| at.elapsed() < Duration::from_secs(1);
            let settling = self.changed.as_ref().is_some_and(is_fresh) || self.set_again.get(&id).is_some_and(is_fresh);
            if passed.is_some_and(|p| p.1) {
                self.clean_pushed_flags(state.moment.stack_at());
            }
            if slots != 0 || stepped {
                let came = if stepped { Came::Stepped } else { Came::Reported };
                if self.arrive(slots, &owners, state.moment, came) {
                    return None;
                }
            } else if !is_asked && self.owed.remove(&id).is_none() && !settling && !self.was_ours(id) {
                return Some(DBG_EXCEPTION_NOT_HANDLED);
            }
        } else {
            // Under the VEH debugger a thread that fails does not wait for us, and keeps its own places.
            if self.veh.is_none() {
                // Not when it was passing a breakpoint: it would be at that once more.
                if passed.is_none() && thread.is_some_and(|thread| self.fails_again(thread, id, record)) {
                    return Some(DBG_CONTINUE);
                }
            }
            self.trace_raised(id, record.ExceptionCode, record.ExceptionAddress as u64);
            return Some(DBG_EXCEPTION_NOT_HANDLED);
        }
        Some(DBG_CONTINUE)
    }

    /// What a thread was doing when it reported, and its places as they should be from here on.
    fn report(&self, thread: HANDLE, id: u32, resume: bool) -> Option<State> {
        if self.veh.is_none() {
            return self.arm(thread, id, Some(resume));
        }
        let waiting = self.waiting.as_ref().filter(|w| w.report.thread == id)?;
        self.noted(&waiting.report)
    }

    /// Whether the handler noted one of our places as hit by this thread, even if the place is gone by now (a pause
    /// that has ended leaves such reports queued): the game must not get them.
    fn was_ours(&self, id: u32) -> bool {
        let Some(waiting) = self.waiting.as_ref().filter(|w| w.report.thread == id) else { return false };
        let marks = match self.process.is_64 {
            true => read_context::<CONTEXT>(&waiting.report.context).map(|c| c.Dr6),
            false => read_context::<WOW64_CONTEXT>(&waiting.report.context).map(|c| c.Dr6 as u64),
        };
        marks.is_some_and(|m| m & 0xf != 0)
    }

    /// The same from what the handler noted.
    fn noted(&self, report: &veh::Report) -> Option<State> {
        let mut moment = Moment::new(report.thread);
        // Which places it was about, and where they were then: they may be other ones by now.
        let (marks, places) = if self.process.is_64 {
            let c = read_context::<CONTEXT>(&report.context)?;
            fill_64(&mut moment, &c);
            (c.Dr6, [c.Dr0, c.Dr1, c.Dr2, c.Dr3])
        } else {
            let c = read_context::<WOW64_CONTEXT>(&report.context)?;
            fill_32(&mut moment, &c);
            (c.Dr6 as u64, [c.Dr0, c.Dr1, c.Dr2, c.Dr3].map(u64::from))
        };
        moment.stack = report.stack.clone();
        let mut slots = 0;
        for (i, owner) in self.slots_of(report.thread).iter().enumerate() {
            if marks & 1 << i != 0 && owner.as_ref().is_some_and(|slot| slot.address == places[i]) {
                slots |= 1 << i;
            }
        }
        Some(State { slots, moment })
    }

    /// Lets a thread go on from its report.
    fn go_on(&mut self, id: u32, answer: NTSTATUS) {
        if self.veh.is_none() {
            unsafe { ContinueDebugEvent(self.process.pid, id, answer) };
            return;
        }
        let Some(waiting) = self.waiting.take() else { return };
        if let Some(veh) = &self.veh {
            veh.answer(waiting.report.number, &waiting.context.borrow(), answer == DBG_CONTINUE);
        }
        for thread in waiting.frozen.iter().filter_map(|id| self.threads.get(id)) {
            unsafe { ResumeThread(*thread as HANDLE) };
        }
    }

    /// The next thread that waits in the handler, if it may have its turn.
    fn answer_waiting(&mut self) -> bool {
        if self.waiting.is_some() {
            return false;
        }
        let Some(at) = self.deferred.iter().position(|r| !self.has_to_wait(r.thread)) else { return false };
        let Some(report) = self.deferred.remove(at) else { return false };
        let (id, code, address) = (report.thread, report.exception, report.address);

        // A new one may get to us before we have found it. Its `int3` would be taken for the game's own.
        if !self.threads.contains_key(&id) {
            self.find_threads();
        }
        let others = self.threads.iter().filter(|(other, _)| **other != id);
        let frozen = others.filter(|(_, thread)| unsafe { SuspendThread(**thread as HANDLE) } != u32::MAX);
        let frozen = frozen.map(|(id, _)| *id).collect();
        let context = RefCell::new(report.context.clone());
        self.waiting = Some(Waiting { report, context, frozen });
        // Nobody greets us here.
        let mut greetings = vec![EXCEPTION_BREAKPOINT];
        let mut record: EXCEPTION_RECORD = unsafe { zeroed() };
        (record.ExceptionCode, record.ExceptionAddress) = (code, address as usize as *mut _);
        let said = unsafe { self.exception(id, &record, &mut greetings) };
        if let Some(said) = said {
            // It may have run into a place that is ours no more, and would do so again.
            self.keep_thread(id);
            if said == DBG_CONTINUE && self.pass.is_none() {
                // Not to report the same instruction once more.
                let ip = self.waiting.as_ref().and_then(|w| self.noted(&w.report)).map(|s| s.moment.ip);
                if let Some(ip) = ip.filter(|ip| self.code_slots(id, *ip) != 0) {
                    self.set_flags(id, ip, self.trapped.contains(&id));
                }
            }
            self.go_on(id, said);
        }
        true
    }

    /// Without being a debugger: the threads are found and set by us, and the reports come from the handler.
    fn run_veh(&mut self, commands: &Receiver<stop::Command>) {
        let mut looked = None;
        let mut heard = Instant::now();
        let mut paused = Instant::now();
        while !self.shared.stop.load(Relaxed) && self.process.is_alive() {
            if looked.is_none_or(|at: Instant| at.elapsed() > Duration::from_millis(10)) {
                looked = Some(Instant::now());
                self.find_threads();
            }
            if let Some(veh) = &self.veh {
                veh.live();
            }
            let taken = self.take_reports();
            let answered = self.answer_waiting();
            self.obey(commands);
            self.tend_trace();
            self.settle();
            self.keep_slots();
            self.take_back_steps();
            // A thread may have been on its way out of our handler or of Windows, where the mark gets lost.
            if paused.elapsed() > Duration::from_millis(20) && self.held.is_none() {
                paused = Instant::now();
                for id in self.threads.keys().copied().collect::<Vec<_>>() {
                    self.pause_thread(id);
                }
            }
            if taken || answered {
                heard = Instant::now();
            } else {
                if heard.elapsed() > Duration::from_millis(10) {
                    self.hurry_pass();
                }
                // While a thread waits for us it says so at once. Watches do not, and are looked for often.
                match &self.veh {
                    Some(veh) if self.pass.is_some() || !self.trapped.is_empty() => veh.wait(1),
                    _ => std::thread::sleep(Duration::from_millis(1)),
                }
            }
        }
        self.leaves = true;
        let is_let_go = self.shared.stop.load(Relaxed);
        self.end_trace(if is_let_go { crate::trace::End::LetGo } else { crate::trace::End::GameEnded });
        self.end_way();
        self.end_pass();
        self.plant(&[]);
        unsafe { self.change(&[]) };
        self.end_steps();
        self.release(false);
        // What a thread has reported by now needs an answer, or is about to: until all is quiet for a while.
        let (end, mut heard) = (Instant::now() + Duration::from_secs(1), Instant::now());
        let is_quiet = |heard: Instant| heard.elapsed() > Duration::from_millis(100);
        while (!is_quiet(heard) || self.is_awaited()) && Instant::now() < end && self.process.is_alive() {
            if let Some(veh) = &self.veh {
                veh.live();
            }
            self.keep_slots();
            self.take_back_steps();
            if self.take_reports() | self.answer_waiting() {
                heard = Instant::now();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        for (_, thread) in self.threads.drain() {
            unsafe { CloseHandle(thread as HANDLE) };
        }
    }

    fn find_threads(&mut self) {
        let Ok(mut there) = self.process.threads(veh::RIGHTS) else { return };
        let ids: HashSet<u32> = there.iter().map(|(id, _)| *id).collect();
        let gone: Vec<u32> = self.threads.keys().filter(|id| !ids.contains(id)).copied().collect();
        for id in gone {
            if self.is_passing(id) {
                self.end_pass();
            }
            if let Some(thread) = self.threads.remove(&id) {
                unsafe { CloseHandle(thread as HANDLE) };
            }
            self.trapped.remove(&id);
            self.owed.remove(&id);
            self.pushing.remove(&id);
            self.set_again.remove(&id);
            self.lost(id);
            self.trace_lost(id);
        }
        there.retain(|(id, handle)| {
            let is_new = !self.threads.contains_key(id);
            if !is_new {
                unsafe { CloseHandle(*handle) };
            }
            is_new
        });
        for (id, thread) in there {
            self.threads.insert(id, thread as isize);
            unsafe {
                if self.touched != 0 && SuspendThread(thread) != u32::MAX {
                    self.arm(thread, id, None);
                    ResumeThread(thread);
                }
                // While the game is stopped nothing new runs either.
                if let Some(waiting) = &mut self.waiting
                    && SuspendThread(thread) != u32::MAX
                {
                    waiting.frozen.push(id);
                }
            }
            self.freeze_new(id);
            self.pause_thread(id);
        }
    }

    /// True if there were any. Not for ever, so that the rest gets its turn too. Watches are noted at once, the
    /// others wait for their turn.
    fn take_reports(&mut self) -> bool {
        let mut any = false;
        for _ in 0..256 {
            let Some(report) = self.veh.as_mut().and_then(veh::Veh::take) else { break };
            any = true;
            if report.waits {
                self.deferred.push_back(report);
                continue;
            }
            let Some(state) = self.noted(&report) else { continue };
            self.charged.clear();
            self.hit(state.slots, &self.slots.clone(), &Arc::new(state.moment), false);
        }
        self.charged.clear();
        any
    }

    /// Catches up with what is wanted.
    fn settle(&mut self) {
        let revision = self.shared.revision.load(Relaxed);
        let wanted = locked(&self.shared.wanted).clone();
        let has = |w: &Arc<Watch>| self.slots.iter().flatten().any(|s| Arc::ptr_eq(&s.watch, w));
        let is_same =
            wanted.iter().all(|w| w.is_in_code() || has(w)) && self.slots.iter().flatten().count() == used(&wanted);
        if self.needs_planting(&wanted) {
            self.plant(&wanted);
        }
        if revision != self.revision || !is_same {
            self.revision = revision;
            unsafe { self.change(&wanted) };
        }
        self.shared.settled.store(revision, Relaxed);
    }

    /// Gives the slots to these watches, in all threads.
    unsafe fn change(&mut self, wanted: &[Arc<Watch>]) {
        let old = self.slots.clone();
        let old_touched = self.touched;
        let has = |slot: &Option<Slot>, w: &Arc<Watch>| slot.as_ref().is_some_and(|s| Arc::ptr_eq(&s.watch, w));
        for slot in &mut self.slots {
            if !wanted.iter().any(|w| has(slot, w) && !w.is_in_code()) {
                *slot = None;
            }
        }
        for watch in wanted.iter().filter(|w| !w.is_in_code() && !old.iter().any(|slot| has(slot, w))) {
            for &(address, len) in &watch.pieces {
                if let Some(at) = self.slots.iter().position(Option::is_none) {
                    self.slots[at] = Some(Slot { watch: watch.clone(), address, len });
                    self.placed.insert(address);
                    self.touched |= 1 << at;
                }
            }
        }
        *locked(&self.shared.placed) = self.slots.clone().map(|slot| slot.map(|s| s.watch));
        self.known.clear();
        self.arm_all(&old, old_touched);
    }

    /// Sets the slots of all threads as they are now. `old` is what they were.
    fn arm_all(&mut self, old: &Slots, old_touched: u8) {
        self.changed = Some(Instant::now());
        // The handler has to know them before any thread can report them.
        if let Some(veh) = &mut self.veh {
            let is_code = |i: &usize| self.slots[*i].as_ref().is_some_and(|s| s.watch.access.is_code());
            let stops = |i: &usize| self.slots[*i].as_ref().is_some_and(|s| s.watch.stops);
            let code = (0..SLOTS).filter(is_code).fold(0, |all, i| all | 1 << i);
            let stops = (0..SLOTS).filter(stops).fold(0, |all, i| all | 1 << i);
            let places = std::array::from_fn(|i| self.slots[i].as_ref().map_or(0, |s| s.address));
            veh.set_masks(places, self.touched, code, stops);
        }
        for (id, thread) in self.threads.clone() {
            let thread = thread as HANDLE;
            unsafe {
                if SuspendThread(thread) == u32::MAX {
                    continue;
                }
                self.arm_held(thread, id, old, old_touched);
                ResumeThread(thread);
            }
        }
    }

    /// Arming wipes the mark of what is on its way to us, so it is kept here.
    fn arm_held(&mut self, thread: HANDLE, id: u32, old: &Slots, old_touched: u8) {
        if let Some(state) = self.arm(thread, id, None)
            && state.slots & old_touched != 0
            && self.veh.is_none()
        {
            let pending = self.pending.entry(id).or_insert_with(|| (0, old.clone()));
            pending.0 |= state.slots & old_touched;
        }
    }

    /// False once the game has ended.
    unsafe fn answer(&mut self, event: &DEBUG_EVENT, greetings: &mut Vec<i32>) -> bool {
        unsafe {
            let mut answer = DBG_CONTINUE;
            let mut alive = true;
            let id = event.dwThreadId;
            let began = Instant::now();
            self.pace.reported(id, began);
            if !self.is_passing(id) {
                self.charged.clear();
            }
            if event.dwDebugEventCode == EXCEPTION_DEBUG_EVENT && self.has_to_wait(id) {
                // It stands still, and says it again when it goes on.
                ContinueDebugEvent(event.dwProcessId, id, DBG_REPLY_LATER);
                return true;
            }
            match event.dwDebugEventCode {
                CREATE_PROCESS_DEBUG_EVENT => {
                    let info = event.u.CreateProcessInfo;
                    if !info.hFile.is_null() {
                        CloseHandle(info.hFile);
                    }
                    self.threads.insert(id, info.hThread as isize);
                    self.meet(id, info.hThread);
                    self.arm(info.hThread, id, None);
                }
                CREATE_THREAD_DEBUG_EVENT => {
                    let thread = event.u.CreateThread.hThread;
                    self.threads.insert(id, thread as isize);
                    self.meet(id, thread);
                    self.arm(thread, id, None);
                    self.freeze_new(id);
                    self.pause_thread(id);
                }
                EXIT_THREAD_DEBUG_EVENT => {
                    if self.is_passing(id) {
                        self.end_pass();
                    }
                    self.threads.remove(&id);
                    self.hidden.remove(&id);
                    self.pending.remove(&id);
                    self.trapped.remove(&id);
                    self.owed.remove(&id);
                    self.pushing.remove(&id);
                    self.set_again.remove(&id);
                    self.lost(id);
                    self.trace_lost(id);
                }
                EXIT_PROCESS_DEBUG_EVENT => alive = false,
                LOAD_DLL_DEBUG_EVENT => {
                    if !event.u.LoadDll.hFile.is_null() {
                        CloseHandle(event.u.LoadDll.hFile);
                    }
                    self.trace_modules_changed();
                }
                EXCEPTION_DEBUG_EVENT => {
                    let record = event.u.Exception.ExceptionRecord;
                    match self.exception(id, &record, greetings) {
                        Some(said) => answer = said,
                        None => return true,
                    }
                }
                _ => {}
            }
            self.take_pace(id);
            ContinueDebugEvent(event.dwProcessId, event.dwThreadId, answer);
            self.charge(began.elapsed());
            alive
        }
    }

    /// Debug register 7 with our slots as they should be, and the others as they were.
    fn control(&self, slots: &Slots, old: u64) -> u64 {
        let mut out = old;
        for (i, slot) in slots.iter().enumerate().filter(|(i, _)| self.touched & 1 << i != 0) {
            out &= !(0b11 << (2 * i) | 0b1111 << (16 + 4 * i));
            if let Some(slot) = slot {
                let kind = match slot.watch.access {
                    Access::Code | Access::Callers => 0b00,
                    Access::Writes => 0b01,
                    _ => 0b11,
                };
                let len = match slot.len {
                    8 => 0b10,
                    len => len as u64 - 1,
                };
                out |= 0b01 << (2 * i) | (kind | len << 2) << (16 + 4 * i);
            }
        }
        out
    }

    /// Sets the slots of a thread that stands still. What it was doing, if that can be read:
    /// with all registers when it stands still because of a `report`, which may be from before the slots changed.
    fn arm(&self, thread: HANDLE, id: u32, report: Option<bool>) -> Option<State> {
        let full = report.is_some();
        let none = Slots::default();
        let own = self.slots_of(id);
        let slots = if self.hidden.contains_key(&id) { &none } else { &*own };
        // A watched instruction reports before it runs, and would do so again and again.
        let stays = |ip: u64, marks: u64| {
            slots.iter().enumerate().any(|(i, slot)| {
                let is_here = slot.as_ref().is_some_and(|s| s.watch.access.is_code() && s.address == ip);
                is_here && (marks & 1 << i != 0 || report == Some(true))
            })
        };
        let place = |i: usize, old: u64| match &slots[i] {
            Some(slot) => slot.address,
            None if self.touched & 1 << i != 0 => 0,
            None => old,
        };
        let mut moment = Moment::new(id);
        let marks;
        unsafe {
            if self.process.is_64 {
                let mut context: Aligned = zeroed();
                let c = &mut context.0;
                c.ContextFlags = DEBUG_64;
                if full {
                    c.ContextFlags |= CONTEXT_FULL_AMD64 | CONTEXT_SEGMENTS_AMD64;
                }
                if GetThreadContext(thread, c) == 0 {
                    return None;
                }
                marks = c.Dr6;
                if full {
                    fill_64(&mut moment, c);
                }
                c.ContextFlags = DEBUG_64;
                if full && stays(c.Rip, marks) {
                    c.ContextFlags |= CONTEXT_CONTROL_AMD64;
                    c.EFlags |= RESUME;
                }
                let old = [c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7];
                (c.Dr0, c.Dr1, c.Dr2, c.Dr3) = (place(0, c.Dr0), place(1, c.Dr1), place(2, c.Dr2), place(3, c.Dr3));
                c.Dr6 = 0;
                c.Dr7 = self.control(slots, c.Dr7);
                // Often nothing changes, and this is a good part of what a step takes.
                if old != [c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7] || marks & 0b1111 != 0 || c.ContextFlags != DEBUG_64 {
                    SetThreadContext(thread, c);
                }
            } else {
                let mut c: WOW64_CONTEXT = zeroed();
                c.ContextFlags = DEBUG_32;
                if full {
                    c.ContextFlags |= WOW64_CONTEXT_FULL | WOW64_CONTEXT_EXTENDED_REGISTERS;
                }
                if Wow64GetThreadContext(thread, &mut c) == 0 {
                    return None;
                }
                marks = c.Dr6 as u64;
                if full {
                    fill_32(&mut moment, &c);
                }
                c.ContextFlags = DEBUG_32;
                if full && stays(c.Eip as u64, marks) {
                    c.ContextFlags |= WOW64_CONTEXT_CONTROL;
                    c.EFlags |= RESUME;
                }
                let at = |i, old: u32| place(i, old as u64) as u32;
                let old = [c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7];
                (c.Dr0, c.Dr1, c.Dr2, c.Dr3) = (at(0, c.Dr0), at(1, c.Dr1), at(2, c.Dr2), at(3, c.Dr3));
                c.Dr6 = 0;
                c.Dr7 = self.control(slots, c.Dr7 as u64) as u32;
                if old != [c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7] || marks & 0b1111 != 0 || c.ContextFlags != DEBUG_32 {
                    Wow64SetThreadContext(thread, &c);
                }
            }
        }
        Some(State { slots: marks as u8 & self.touched, moment })
    }

    fn read_stack(&self, moment: &mut Moment) {
        let mut stack = vec![0; STACK];
        let failed = self.process.read_parts(moment.stack_at(), &mut stack);
        stack.truncate(failed.first().map_or(STACK, |f| f.start));
        moment.stack = stack;
    }

    /// Notes it with the watches it is about, and returns those.
    /// `here`: also breakpoints in the code where the thread is.
    fn hit(&mut self, slots: u8, owners: &Slots, moment: &Arc<Moment>, here: bool) -> Vec<Arc<Watch>> {
        // One instruction can use both slots of a value.
        let mut done: Vec<Arc<Watch>> = Vec::new();
        for (i, owner) in owners.iter().enumerate() {
            if let Some(Slot { watch, .. }) = owner
                && slots & 1 << i != 0
                && watch.is_running()
                && !done.iter().any(|w| Arc::ptr_eq(w, watch))
            {
                done.push(watch.clone());
                match watch.access {
                    Access::Code if watch.stops => note_arrival(watch, moment),
                    Access::Code => self.note_places(watch, moment),
                    Access::Callers => self.note_caller(watch, moment),
                    _ => self.note(watch, moment),
                }
            }
        }
        let planted = if here { self.planted_at(moment.ip) } else { Vec::new() };
        for watch in planted {
            // It may have been in the processor a moment ago.
            if done.iter().any(|w| Arc::ptr_eq(w, &watch)) {
                continue;
            }
            match watch.access {
                _ if watch.stops => note_arrival(&watch, moment),
                Access::Callers => self.note_caller(&watch, moment),
                _ => self.note_places(&watch, moment),
            }
            done.push(watch);
        }
        done
    }

    /// The places that a watched instruction is about to use.
    fn note_places(&mut self, watch: &Arc<Watch>, moment: &Moment) {
        let last = Arc::new(Moment { is_before: true, ..moment.clone() });
        let mut hits = locked(&watch.hits);
        for (address, does) in touched(&*self.process, watch.address, self.process.is_64, moment) {
            let key = (Arc::as_ptr(watch) as usize, address);
            let at = *self
                .known
                .entry(key)
                .or_insert_with(|| hits.iter().position(|h| h.address == address).or(Some(hits.len())));
            match at {
                Some(at) if at < hits.len() => {
                    hits[at].count += 1;
                    hits[at].last = last.clone();
                }
                Some(_) if hits.len() < MOST_PLACES => {
                    hits.push(Hit { address, does, count: 1, last: last.clone() });
                }
                _ => _ = self.known.remove(&key),
            }
        }
    }

    fn note(&mut self, watch: &Arc<Watch>, moment: &Arc<Moment>) {
        let mut hits = locked(&watch.hits);
        let key = (Arc::as_ptr(watch) as usize, moment.ip);
        if let Some(at) = self.known.get(&key) {
            if let Some(at) = at {
                hits[*at].count += 1;
                hits[*at].last = moment.clone();
            }
            return;
        }
        // The processor reports afterwards, so it was the instruction before.
        let counter = moment.registers[1];
        let found = instruction_before(&*self.process, moment.ip, self.process.is_64, counter)
            .filter(|(_, does)| watch.access != Access::Reads || does.reads);
        // A repeated instruction can be met both halfway and at its end.
        let at = found.map(|(address, does)| match hits.iter_mut().position(|h| h.address == address) {
            Some(at) => {
                hits[at].count += 1;
                hits[at].last = moment.clone();
                at
            }
            None => {
                hits.push(Hit { address, does, count: 1, last: moment.clone() });
                hits.len() - 1
            }
        });
        self.known.insert(key, at);
    }
}

/// A context as it lies in memory.
fn read_context<T>(bytes: &[u8]) -> Option<T> {
    // Both kinds are plain numbers, so any bytes of the right length are one.
    (bytes.len() == size_of::<T>()).then(|| unsafe { bytes.as_ptr().cast::<T>().read_unaligned() })
}

fn fill_64(moment: &mut Moment, c: &CONTEXT) {
    moment.ip = c.Rip;
    moment.flags = c.EFlags;
    moment.registers =
        [c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15];
    moment.segments = [c.SegCs, c.SegDs, c.SegEs, c.SegFs, c.SegGs, c.SegSs];
    let floats = (&raw const c.Anonymous).cast::<[u8; 512]>();
    moment.set_floats(unsafe { &*floats });
}

fn fill_32(moment: &mut Moment, c: &WOW64_CONTEXT) {
    moment.ip = c.Eip as u64;
    moment.flags = c.EFlags;
    let registers = [c.Eax, c.Ecx, c.Edx, c.Ebx, c.Esp, c.Ebp, c.Esi, c.Edi];
    for (to, from) in moment.registers.iter_mut().zip(registers) {
        *to = from as u64;
    }
    moment.segments = [c.SegCs, c.SegDs, c.SegEs, c.SegFs, c.SegGs, c.SegSs].map(|s| s as u16);
    moment.set_floats(&c.ExtendedRegisters);
    // What comes after the first eight belongs to nobody here.
    moment.vectors[8..].fill([0; 16]);
}

/// Someone got to a breakpoint.
fn note_arrival(watch: &Watch, moment: &Arc<Moment>) {
    let mut hits = locked(&watch.hits);
    match hits.first_mut() {
        Some(hit) => {
            hit.count += 1;
            hit.last = moment.clone();
        }
        None => hits.push(Hit { address: watch.address, does: MemoryUse::default(), count: 1, last: moment.clone() }),
    }
}

#[cfg(test)]
mod tests {
    use super::{pieces, watched_bytes};

    #[test]
    fn the_processor_only_watches_aligned_places() {
        assert_eq!([watched_bytes(0x1008, 8, 8), watched_bytes(0x1004, 8, 8), watched_bytes(0x1002, 4, 8)], [8, 4, 2]);
        assert_eq!(
            [watched_bytes(0x1008, 8, 4), watched_bytes(0x1001, 4, 8), watched_bytes(0x1000, 100, 8)],
            [4, 1, 8]
        );
    }

    #[test]
    fn a_value_takes_two_slots_when_it_does_not_fit_in_one() {
        assert_eq!(pieces(0x1000, 4, 8), [(0x1000, 4)]);
        assert_eq!(pieces(0x1002, 4, 8), [(0x1002, 2), (0x1004, 2)]);
        assert_eq!(pieces(0x1000, 8, 4), [(0x1000, 4), (0x1004, 4)]);
        assert_eq!(pieces(0x1000, 100, 8), [(0x1000, 8)], "of a text only the start");
        assert_eq!(pieces(0x1000, 0, 8), [(0x1000, 1)]);
    }
}
