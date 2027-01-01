//! What a thread did from an instruction on, line by line. `watch/trace.rs` records it.

use crate::Memory;
use crate::address::module_at;
use crate::code::{MemoryUse, memory_uses};
use crate::condition::Condition;
use crate::moment::{Moment, float_text, number_text, place_of};
use crate::process::Module;
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, MemorySize, UsedMemory};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// So many lines fit into about 60 MB, or 160 MB when each changes a float.
pub const MOST_LINES: usize = 300_000;
/// Kept of the stack at every call: what is handed over.
const ARGUMENTS: usize = 128;

/// What to record, and when to stop.
#[derive(Clone)]
pub struct Plan {
    /// It starts when a thread gets there.
    pub from: u64,
    /// Lines at most.
    pub most: usize,
    /// At most, from the first line on.
    pub time: Duration,
    /// Go along into what is called. Otherwise a call is one line.
    pub into_calls: bool,
    /// Also into Windows' own modules.
    pub into_windows: bool,
    /// Leave out all that happens outside the module it starts in.
    pub stays: bool,
    pub start_if: Option<Condition>,
    /// The last line, once a thread gets there.
    pub until: Option<u64>,
    pub until_if: Option<Condition>,
}

impl Plan {
    pub fn new(from: u64) -> Plan {
        Plan {
            from,
            most: 10_000,
            time: Duration::from_secs(10),
            into_calls: true,
            into_windows: false,
            stays: false,
            start_if: None,
            until: None,
            until_if: None,
        }
    }
}

/// What to record, as it is typed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TraceWish {
    pub from: u64,
    pub most: String,
    pub seconds: String,
    /// Go along into what is called.
    pub into_calls: bool,
    pub into_windows: bool,
    /// Only what happens in the module it starts in.
    pub stays: bool,
    /// Conditions, or empty.
    pub start_if: String,
    pub until_if: String,
    /// An address, or empty.
    pub until: String,
}

impl Default for TraceWish {
    fn default() -> Self {
        TraceWish {
            from: 0,
            most: "10000".into(),
            seconds: "10".into(),
            into_calls: true,
            into_windows: false,
            stays: false,
            start_if: String::new(),
            until_if: String::new(),
            until: String::new(),
        }
    }
}

/// Why nothing more is recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// As many lines as were asked for.
    Full,
    Time,
    /// It got to the address, or the condition holds.
    There,
    /// The user has seen enough.
    Cancelled,
    /// The game stopped at a breakpoint or for a pause.
    Stopped,
    /// Back in code that is not recorded, and nobody can tell where it leaves that again.
    Left,
    /// The instruction failed, with this number of Windows. The game may well handle that itself.
    Raised(u32),
    ThreadEnded,
    GameEnded,
    LetGo,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// No thread got to the first line yet.
    Waits,
    Records,
    Done(End),
}

/// What an instruction did with memory. Values only up to 8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub address: u64,
    pub size: usize,
    pub does: MemoryUse,
    pub before: Option<u64>,
    /// Only where it writes, and not of the last line.
    pub after: Option<u64>,
    is_float: bool,
}

impl Used {
    /// One of its values as the kind of number that the instruction works with.
    pub fn text(&self, value: u64) -> String {
        match (self.is_float, self.size) {
            (true, 4) => float_text(f32::from_bits(value as u32) as f64),
            (true, _) => float_text(f64::from_bits(value)),
            _ => number_text(value, self.size),
        }
    }
}

/// A thread right before an instruction.
#[derive(Clone, Debug)]
pub struct Line {
    pub ip: u64,
    pub registers: [u64; 16],
    pub flags: u32,
    /// How many calls further in than the first line. Below zero once that function is done.
    pub depth: i32,
    pub used: Option<Used>,
    code: u32,
    floats: u32,
    /// Only at a call.
    stack: Option<u32>,
}

#[derive(Clone, PartialEq)]
struct Floats {
    vectors: [[u8; 16]; 16],
    old: [Option<[u8; 10]>; 8],
    mxcsr: u32,
}

/// An instruction as it was when the thread got there. Code can change.
pub(crate) struct Code {
    ip: u64,
    bytes: [u8; 15],
    pub instruction: Instruction,
    uses: Vec<(UsedMemory, MemoryUse)>,
}

impl Memory for Code {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let there = &self.bytes[..self.instruction.len()];
        let at = address.wrapping_sub(self.ip) as usize;
        let Some(from) = there.get(at..).and_then(|b| b.get(..buffer.len())) else { return false };
        buffer.copy_from_slice(from);
        true
    }

    /// A disassembler asks for as long as an instruction can be, and gets what there is of this one.
    fn read_parts(&self, address: u64, buffer: &mut [u8]) -> Vec<std::ops::Range<usize>> {
        let there = &self.bytes[..self.instruction.len()];
        let from = there.get(address.wrapping_sub(self.ip) as usize..).unwrap_or_default();
        let length = from.len().min(buffer.len());
        buffer[..length].copy_from_slice(&from[..length]);
        if length < buffer.len() { std::iter::once(length..buffer.len()).collect() } else { Vec::new() }
    }
}

#[derive(Default)]
pub struct Record {
    pub thread: u32,
    pub lines: Vec<Line>,
    began: Option<Instant>,
    segments: [u16; 6],
    codes: Vec<Code>,
    /// The latest code at each address.
    known: HashMap<u64, u32>,
    /// One for all lines up to the next change.
    floats: Vec<Floats>,
    stacks: Vec<Vec<u8>>,
}

pub struct Trace {
    /// Another one for each trace.
    pub id: u64,
    pub plan: Plan,
    pub is_64: bool,
    record: Mutex<Record>,
    count: AtomicUsize,
    state: Mutex<State>,
    took: Mutex<Duration>,
    pub(crate) is_cancelled: AtomicBool,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Trace {
    pub(crate) fn new(plan: Plan, is_64: bool) -> Trace {
        static TRACES: AtomicU64 = AtomicU64::new(1);
        let plan = Plan { most: plan.most.clamp(1, MOST_LINES), ..plan };
        Trace {
            id: TRACES.fetch_add(1, Relaxed),
            plan,
            is_64,
            record: Mutex::default(),
            count: AtomicUsize::new(0),
            state: Mutex::new(State::Waits),
            took: Mutex::default(),
            is_cancelled: AtomicBool::new(false),
        }
    }

    pub fn state(&self) -> State {
        locked(&self.state).clone()
    }

    pub fn is_done(&self) -> bool {
        matches!(*locked(&self.state), State::Done(_))
    }

    /// How many lines there are by now.
    pub fn count(&self) -> usize {
        self.count.load(Relaxed)
    }

    /// Ends it. What was recorded stays.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Relaxed);
    }

    /// How long it has recorded.
    pub fn took(&self) -> Duration {
        let began = locked(&self.record).began;
        match began {
            Some(began) if !self.is_done() => began.elapsed(),
            _ => *locked(&self.took),
        }
    }

    /// The recording waits meanwhile, so not for long.
    pub fn read<T>(&self, look: impl FnOnce(&Record) -> T) -> T {
        look(&locked(&self.record))
    }

    pub(crate) fn begin(&self, moment: &Moment) {
        let mut record = locked(&self.record);
        (record.thread, record.began, record.segments) = (moment.thread, Some(Instant::now()), moment.segments);
        *locked(&self.state) = State::Records;
    }

    /// The first reason counts.
    pub(crate) fn finish(&self, end: End) {
        let took = self.took();
        let mut state = locked(&self.state);
        if !matches!(*state, State::Done(_)) {
            *locked(&self.took) = took;
            *state = State::Done(end);
        }
    }

    /// Adds a line, and the new value to the line before. Returns what comes next, if that can be told.
    pub(crate) fn add(&self, memory: &dyn Memory, moment: &Moment, depth: i32) -> Option<Instruction> {
        let mut record = locked(&self.record);
        let record = &mut *record;
        record.end_line(memory);
        let code = record.code_at(memory, moment.ip, self.is_64)?;
        let Code { instruction, uses, .. } = &record.codes[code as usize];
        let instruction = *instruction;
        let used = uses.iter().find_map(|(used, does)| {
            let (address, size) = (place_of(used, moment)?, instruction.memory_size().size());
            let is_float = matches!(instruction.memory_size(), MemorySize::Float32 | MemorySize::Float64);
            Some(Used { address, size, does: *does, before: value(memory, address, size), after: None, is_float })
        });
        let floats = Floats { vectors: moment.vectors, old: moment.old_floats, mxcsr: moment.mxcsr };
        if record.floats.last() != Some(&floats) {
            record.floats.push(floats);
        }
        let is_call = matches!(instruction.flow_control(), FlowControl::Call | FlowControl::IndirectCall);
        let stack = is_call.then(|| {
            let mut stack = vec![0; ARGUMENTS];
            let failed = memory.read_parts(moment.stack_at(), &mut stack);
            stack.truncate(failed.first().map_or(ARGUMENTS, |f| f.start));
            record.stacks.push(stack);
            record.stacks.len() as u32 - 1
        });
        let (ip, registers, flags) = (moment.ip, moment.registers, moment.flags);
        let floats = record.floats.len() as u32 - 1;
        record.lines.push(Line { ip, registers, flags, depth, used, code, floats, stack });
        self.count.store(record.lines.len(), Relaxed);
        Some(instruction)
    }

    /// The thread is past the last line, wherever it is now.
    pub(crate) fn end_line(&self, memory: &dyn Memory) {
        locked(&self.record).end_line(memory);
    }
}

fn value(memory: &dyn Memory, address: u64, size: usize) -> Option<u64> {
    let mut raw = [0; 8];
    let is_there = (1..=8).contains(&size) && memory.read(address, &mut raw[..size]);
    is_there.then(|| u64::from_le_bytes(raw))
}

impl Record {
    fn end_line(&mut self, memory: &dyn Memory) {
        if let Some(used) = self.lines.last_mut().and_then(|l| l.used.as_mut())
            && used.does.writes
            && used.after.is_none()
        {
            used.after = value(memory, used.address, used.size);
        }
    }

    fn code_at(&mut self, memory: &dyn Memory, ip: u64, is_64: bool) -> Option<u32> {
        let mut bytes = [0; 15];
        let mut len = bytes.len();
        if !memory.read(ip, &mut bytes) {
            len = memory.read_parts(ip, &mut bytes).first().map_or(bytes.len(), |f| f.start);
        }
        if let Some(at) = self.known.get(&ip) {
            let old = &self.codes[*at as usize];
            let there = old.instruction.len();
            if there <= len && old.bytes[..there] == bytes[..there] {
                return Some(*at);
            }
        }
        let bits = if is_64 { 64 } else { 32 };
        let instruction = Decoder::with_ip(bits, &bytes[..len], ip, DecoderOptions::NONE).decode();
        if instruction.is_invalid() {
            return None;
        }
        let mut uses = memory_uses(&instruction);
        // One that copies uses two places: where it copies to matters more.
        uses.sort_by_key(|(_, does)| !does.writes);
        self.codes.push(Code { ip, bytes, instruction, uses });
        let at = self.codes.len() as u32 - 1;
        self.known.insert(ip, at);
        Some(at)
    }

    /// The bytes of the instruction in a line, and nothing else.
    pub fn code(&self, line: usize) -> &dyn Memory {
        &self.codes[self.lines[line].code as usize]
    }

    pub fn instruction(&self, line: usize) -> &Instruction {
        &self.codes[self.lines[line].code as usize].instruction
    }

    /// The registers right before a line ran. The stack only for a call.
    pub fn moment(&self, line: usize) -> Moment {
        let l = &self.lines[line];
        let mut out = Moment::new(self.thread);
        let floats = &self.floats[l.floats as usize];
        (out.ip, out.registers, out.flags, out.segments) = (l.ip, l.registers, l.flags, self.segments);
        (out.vectors, out.old_floats, out.mxcsr) = (floats.vectors, floats.old, floats.mxcsr);
        out.is_before = true;
        // Another one for each line: moments are told apart by it.
        out.at = self.began.unwrap_or(out.at) + Duration::from_nanos(line as u64);
        out.stack = l.stack.map(|at| self.stacks[at as usize].clone()).unwrap_or_default();
        out
    }

    /// How deep the outermost line is.
    pub fn lowest(&self) -> i32 {
        self.lines.iter().map(|l| l.depth).min().unwrap_or(0)
    }

    /// Whether a line called something whose lines come after it.
    pub fn has_inside(&self, line: usize) -> bool {
        self.lines.get(line + 1).is_some_and(|next| next.depth > self.lines[line].depth)
    }

    /// The first line after what a line called.
    pub fn end_of(&self, line: usize) -> usize {
        let depth = self.lines[line].depth;
        let inside = self.lines[line + 1..].iter().take_while(|l| l.depth > depth).count();
        line + 1 + inside
    }

    /// The lines from `from` on that are in sight, when only some calls are open, and how many each hides.
    pub fn shown(&self, from: usize, is_open: impl Fn(u32) -> bool) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        let mut at = from;
        while at < self.lines.len() {
            let next = if self.has_inside(at) && !is_open(at as u32) { self.end_of(at) } else { at + 1 };
            out.push((at as u32, (next - at - 1) as u32));
            at = next;
        }
        out
    }

    /// The calls that a line is in, the innermost first.
    pub fn around(&self, line: usize) -> Vec<u32> {
        let mut out = Vec::new();
        let mut depth = self.lines[line].depth;
        for (at, l) in self.lines[..line].iter().enumerate().rev() {
            if l.depth < depth {
                // Out of a function that was there from the start: nobody called it here.
                if self.has_inside(at) {
                    out.push(at as u32);
                }
                depth = l.depth;
            }
        }
        out
    }

    /// The lines in a range that a search finds.
    pub fn find(&self, query: &Query, range: Range<usize>) -> Vec<u32> {
        let mut was = range.start.checked_sub(1).is_some_and(|at| self.holds(query, at));
        let mut out = Vec::new();
        for at in range.start..range.end.min(self.lines.len()) {
            let is = self.holds(query, at);
            let is_found = match query {
                // Only where it begins to be so.
                Query::Condition(_) => is && !was,
                Query::Number(n) => self.has(at, *n),
            };
            was = is;
            if is_found {
                out.push(at as u32);
            }
        }
        out
    }

    fn holds(&self, query: &Query, line: usize) -> bool {
        let Query::Condition(condition) = query else { return false };
        condition.holds(&Past(&self.lines[line]), &self.moment(line)).unwrap_or(false)
    }

    fn has(&self, line: usize, number: u64) -> bool {
        let l = &self.lines[line];
        let before = line.checked_sub(1).map(|at| &self.lines[at].registers);
        let is_new = |(i, value): (usize, &u64)| *value == number && before.is_none_or(|b| b[i] != number);
        l.ip == number
            || l.registers.iter().enumerate().any(is_new)
            || l.used.is_some_and(|used| {
                number.wrapping_sub(used.address) < used.size.max(1) as u64
                    || used.before == Some(number)
                    || used.after == Some(number)
            })
    }
}

/// Of memory only what an instruction was about to use is known afterwards.
struct Past<'a>(&'a Line);

impl Memory for Past<'_> {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let Some(used) = self.0.used else { return false };
        let at = address.wrapping_sub(used.address) as usize;
        let raw = used.before.unwrap_or_default().to_le_bytes();
        let there = raw.get(..used.size).filter(|_| used.before.is_some());
        let Some(from) = there.and_then(|b| b.get(at..)).and_then(|b| b.get(..buffer.len())) else { return false };
        buffer.copy_from_slice(from);
        true
    }
}

/// What to look for in a trace.
pub enum Query {
    /// Lines from which on it holds.
    Condition(Condition),
    /// Lines at this address, that use it, or where a register or a value in memory becomes it.
    Number(u64),
}

/// Which code is recorded.
pub(crate) struct Area {
    modules: Vec<Module>,
    /// Where the module of the first line is, if only that is recorded. None in it: that line is in no module.
    home: Option<Option<u64>>,
    into_windows: bool,
    /// The module of the last address, and whether that is outside.
    last: (Range<u64>, bool),
}

impl Area {
    pub fn new(plan: &Plan, modules: Vec<Module>) -> Area {
        let home = plan.stays.then(|| module_at(plan.from, &modules).map(|m| m.base));
        // Who starts in there wants to see it.
        let is_in_windows = module_at(plan.from, &modules).is_some_and(Module::is_system);
        Area { modules, home, into_windows: plan.into_windows || is_in_windows, last: (0..0, false) }
    }

    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// The game has loaded another one.
    pub fn renew(&mut self, modules: Vec<Module>) {
        (self.modules, self.last) = (modules, (0..0, false));
    }

    pub fn is_outside(&mut self, address: u64) -> bool {
        if !self.last.0.contains(&address) {
            let module = module_at(address, &self.modules);
            let is_outside = self.home.is_some_and(|home| module.map(|m| m.base) != home)
                || !self.into_windows && module.is_some_and(Module::is_system);
            let range = module.map_or(address..address + 1, |m| m.base..m.base + m.size);
            self.last = (range, is_outside);
        }
        self.last.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A program of its own, in which a call is `call +0`, and everything else a `nop` or `mov [rcx],eax`.
    struct Fake(Vec<u8>);

    impl Memory for Fake {
        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            let at = address.wrapping_sub(0x1000) as usize;
            let Some(from) = self.0.get(at..).and_then(|b| b.get(..buffer.len())) else { return false };
            buffer.copy_from_slice(from);
            true
        }
    }

    fn trace(depths: &[i32]) -> Trace {
        let trace = Trace::new(Plan::new(0x1000), true);
        let mut code = vec![0x90; 256];
        code[..2].copy_from_slice(&[0x89, 0x01]);
        let mut moment = Moment::new(7);
        trace.begin(&moment);
        for (i, depth) in depths.iter().enumerate() {
            moment.ip = if i == 0 { 0x1000 } else { 0x1010 + i as u64 };
            moment.registers[0] = 0x100 * i as u64;
            moment.registers[1] = 0x1080;
            assert!(trace.add(&Fake(code.clone()), &moment, *depth).is_some());
            code[0x80] = 5;
        }
        trace
    }

    #[test]
    fn calls_fold_away_with_all_that_is_in_them() {
        let trace = trace(&[0, 1, 2, 2, 1, 0, 1, 0, -1]);
        trace.read(|r| {
            assert_eq!(r.shown(0, |_| false), [(0, 4), (5, 1), (7, 0), (8, 0)]);
            assert_eq!(r.shown(0, |call| call == 0), [(0, 0), (1, 2), (4, 0), (5, 1), (7, 0), (8, 0)]);
            assert_eq!(r.shown(0, |_| true).len(), 9);
            assert_eq!((r.end_of(0), r.end_of(5), r.lowest()), (5, 7, -1));
            assert_eq!((r.around(3), r.around(6), r.around(7)), (vec![1, 0], vec![5], vec![]));
        });
    }

    #[test]
    fn finds_where_something_begins_to_be_so() {
        let trace = trace(&[0; 6]);
        let condition = |text: &str| Query::Condition(Condition::parse(text, Arc::default(), 8).unwrap());
        trace.read(|r| {
            let find = |query: &Query| r.find(query, 0..100);
            assert_eq!(find(&condition("rax >= 300")), [3]);
            assert_eq!(find(&condition("rax == 100 or rax == 400")), [1, 4]);
            // In two parts, as while it is drawn: not found once more at the start of the second.
            assert!(r.find(&condition("rax >= 300"), 4..6).is_empty());
            assert_eq!((find(&Query::Number(0x200)), find(&Query::Number(0x1013))), (vec![2], vec![3]));
            // What the first line wrote, and where.
            assert_eq!((find(&Query::Number(0x1080)), find(&condition("dword [rcx] == 90909090"))), (vec![0], vec![0]));
            let used = r.lines[0].used.unwrap();
            assert_eq!((used.before, used.after, used.size), (Some(0x9090_9090), Some(0x9090_9005), 4));
            assert_eq!((r.moment(3).registers[0], r.moment(3).thread), (0x300, 7));
        });
    }

    /// The page lists a line by disassembling what was kept of it.
    #[test]
    fn what_is_kept_of_an_instruction_can_be_listed() {
        let trace = trace(&[0, 0]);
        trace.read(|r| {
            let mut disassembler = crate::code::Disassembler::new(true, Default::default());
            for at in 0..2 {
                assert_eq!(disassembler.lines(r.code(at), r.lines[at].ip, 1).len(), 1);
            }
        });
    }
}
