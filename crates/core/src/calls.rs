//! Who called whom: the return addresses on a stack.
//!
//! 64-bit programs carry tables that say what each function puts on the stack, so its callers can be worked
//! out exactly. Without them (32-bit programs, code made while the game runs) all one can do is look for
//! values that come right after a call. Those may be left behind by calls that ended long ago.

use crate::Memory;
use crate::address::module_at;
use crate::code::references;
use crate::metadata::CompiledCode;
use crate::moment::{Moment, call_before};
use crate::process::{Module, Region};
use iced_x86::{Code, Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind, Register};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// Where on the stack the return address is, from the top.
    pub offset: usize,
    pub returns_to: u64,
    /// Follows from the tables of the program, not from what it looks like.
    pub is_certain: bool,
}

/// More are hardly ever of use, and a broken stack could go on for ever.
const MOST: usize = 256;

/// The calls that led to a moment, the latest first. `is_code` says whether an address may hold code.
pub fn calls(
    memory: &dyn Memory,
    modules: &[Module],
    is_64: bool,
    moment: &Moment,
    is_code: impl Fn(u64) -> bool,
) -> Vec<Call> {
    trace(memory, modules, is_64, moment, is_code).0
}

/// Also whether they go back to the first function of the thread, for certain.
pub(crate) fn trace(
    memory: &dyn Memory,
    modules: &[Module],
    is_64: bool,
    moment: &Moment,
    is_code: impl Fn(u64) -> bool,
) -> (Vec<Call>, bool) {
    let mut out = Vec::new();
    let top = moment.stack_at();
    let mut guess_from = 0;
    // A thread in something that is no code was sent there, not called.
    if is_64 && is_code(moment.ip) {
        let memory = Snapshot { memory, moment };
        let mut state = State { ip: moment.ip, registers: moment.registers };
        while state.leave(&memory, modules, out.is_empty()).is_some() {
            // It returns to nowhere: this was the first function of the thread.
            if state.ip == 0 || out.len() == MOST {
                return (out, state.ip == 0);
            }
            let offset = state.registers[SP].wrapping_sub(8).wrapping_sub(top) as usize;
            if !is_code(state.ip) || offset >= moment.stack.len() || offset < guess_from {
                break;
            }
            out.push(Call { offset, returns_to: state.ip, is_certain: true });
            guess_from = offset + 8;
        }
    }
    let size = if is_64 { 8 } else { 4 };
    for (i, value) in moment.slots(size).enumerate().skip(guess_from.div_ceil(size)) {
        if is_code(value) && call_before(memory, value, is_64).is_some() {
            out.push(Call { offset: i * size, returns_to: value, is_certain: false });
        }
    }
    (out, false)
}

/// Where the function around an address starts, by the tables of a 64-bit program. None when they do not say.
pub fn function_start(memory: &dyn Memory, modules: &[Module], address: u64) -> Option<u64> {
    let base = module_at(address, modules)?.base;
    let m = Snapshot { memory, moment: &Moment::new(0) };
    let entry = find_entry(&m, base, (address - base) as u32)??;
    Some(base + first_piece(&m, base, entry)?.start as u64)
}

/// The piece that a function starts in: a piece that lies elsewhere leads to the one before it.
fn first_piece(m: &Snapshot, base: u64, mut entry: Entry) -> Option<Entry> {
    for _ in 0..32 {
        let info = base + entry.info as u64;
        let [version, _, count, _] = m.bytes::<4>(info)?;
        if version >> 3 & 4 == 0 {
            return Some(entry);
        }
        entry = entry_at(m, info + 4 + 2 * (count as u64).next_multiple_of(2))?;
    }
    None
}

/// Whether a jump from a piece of a function ends it. Not one to another piece of the same function, which finds
/// the stack as it was left; one to its start calls itself anew.
fn is_left_by_jump(m: &Snapshot, base: u64, entry: Entry, to: u64) -> bool {
    if (base + entry.start as u64..base + entry.end as u64).contains(&to) {
        return false;
    }
    let Some(at) = to.checked_sub(base).and_then(|at| u32::try_from(at).ok()) else { return true };
    let Some(Some(there)) = find_entry(m, base, at) else { return true };
    let (here, there) = (first_piece(m, base, entry), first_piece(m, base, there));
    match (here, there) {
        (Some(here), Some(there)) => here.start != there.start || at == here.start,
        _ => true,
    }
}

/// Where the function around an address starts: the methods the game compiled first (they say it themselves), then the
/// tables of a 64-bit program.
pub fn known_start(
    memory: &dyn Memory,
    modules: &[Module],
    compiled: Option<&CompiledCode>,
    is_64: bool,
    address: u64,
) -> Option<u64> {
    if let Some(method) = compiled.and_then(|c| c.at(address)) {
        return Some(method.start);
    }
    if is_64 { function_start(memory, modules, address) } else { None }
}

/// How code uses the address of a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Calls,
    /// As the last thing it does, so that the function returns for it.
    Jumps,
    /// Only names it, for somebody else to call.
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    pub at: u64,
    /// Where the function around it starts, when the program's tables say so.
    pub function: Option<u64>,
    pub how: How,
}

fn decode(memory: &dyn Memory, at: u64, is_64: bool) -> Option<Instruction> {
    let mut bytes = [0; 15];
    let failed = memory.read_parts(at, &mut bytes);
    let len = failed.first().map_or(bytes.len(), |f| f.start);
    let i = Decoder::with_ip(if is_64 { 64 } else { 32 }, &bytes[..len], at, DecoderOptions::NONE).decode();
    (!i.is_invalid()).then_some(i)
}

/// All code that calls the function at `target` directly, or takes its address.
pub fn callers(
    memory: &dyn Memory,
    modules: &[Module],
    regions: &[Region],
    compiled: Option<&CompiledCode>,
    is_64: bool,
    target: u64,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<Caller> {
    let found = references(memory, regions, is_64, target, cancelled);
    callers_among(found, memory, modules, compiled, is_64, target, cancelled)
}

/// [`callers`] when the lines that use the function are known already.
pub fn callers_among(
    found: Vec<u64>,
    memory: &dyn Memory,
    modules: &[Module],
    compiled: Option<&CompiledCode>,
    is_64: bool,
    target: u64,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<Caller> {
    let about = |at: u64| {
        if cancelled() {
            return None;
        }
        let how = match decode(memory, at, is_64)?.flow_control() {
            FlowControl::Call => How::Calls,
            FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch => How::Jumps,
            _ => How::Names,
        };
        let function = known_start(memory, modules, compiled, is_64, at);
        // A loop back to its own first line.
        (how != How::Jumps || function != Some(target)).then_some(Caller { at, function, how })
    };
    found.into_par_iter().filter_map(about).collect()
}

/// Where a function that is said to start at `address` really starts, when that is not there.
///
/// None as well when there is no telling, as for most code that the program's tables do not have.
pub fn start_instead(
    memory: &dyn Memory,
    modules: &[Module],
    compiled: Option<&CompiledCode>,
    is_64: bool,
    address: u64,
) -> Option<u64> {
    let start = |at| known_start(memory, modules, compiled, is_64, at);
    if let Some(start) = start(address) {
        return (start != address).then_some(start);
    }
    // Between two functions there are bytes that do nothing, up to the next multiple of 16.
    let mut at = address;
    while at < address + 16 {
        let i = decode(memory, at, is_64)?;
        let is_nothing = matches!(i.mnemonic(), Mnemonic::Nop | Mnemonic::Int3)
            || i.code() == Code::Add_rm8_r8 && {
                let mut two = [1; 2];
                memory.read(at, &mut two) && two == [0, 0]
            };
        if !is_nothing {
            break;
        }
        at += i.len() as u64;
    }
    let is_start = if is_64 { start(at) == Some(at) } else { at.is_multiple_of(16) && !address.is_multiple_of(16) };
    (at != address && is_start).then_some(at)
}

/// The game goes on, so its stack is read from the copy.
struct Snapshot<'a> {
    memory: &'a dyn Memory,
    moment: &'a Moment,
}

impl Snapshot<'_> {
    fn stack(&self, address: u64) -> Option<u64> {
        let at = usize::try_from(address.checked_sub(self.moment.stack_at())?).ok()?;
        Some(u64::from_le_bytes(self.moment.stack.get(at..at.checked_add(8)?)?.try_into().ok()?))
    }

    fn bytes<const N: usize>(&self, address: u64) -> Option<[u8; N]> {
        let mut out = [0; N];
        self.memory.read(address, &mut out).then_some(out)
    }

    fn number(&self, address: u64) -> Option<u32> {
        self.bytes(address).map(u32::from_le_bytes)
    }
}

/// The part of a program's table about one function, or one piece of it.
#[derive(Clone, Copy)]
struct Entry {
    start: u32,
    end: u32,
    info: u32,
}

fn entry_at(m: &Snapshot, address: u64) -> Option<Entry> {
    let bytes = m.bytes::<12>(address)?;
    let part = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some(Entry { start: part(0), end: part(4), info: part(8) })
}

/// Where the entries of a program are, sorted by address, and how many.
fn table(m: &Snapshot, base: u64) -> Option<(u64, u32)> {
    let header = base + m.number(base + 0x3c)? as u64;
    // The fourth of the directories, for programs of 64 bits.
    let directory = header + 24 + 112 + 3 * 8;
    let (table, size) = (m.number(directory)?, m.number(directory + 4)?);
    if table == 0 {
        return None;
    }
    Some((base + table as u64, size / 12))
}

/// A stretch of code that the tables of a 64-bit program know: a function, or a part of one that lies elsewhere.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub start: u64,
    pub end: u64,
    /// Not such a part, but where the function starts.
    pub is_start: bool,
}

/// All pieces with code between two addresses, in order.
pub(crate) fn pieces(memory: &dyn Memory, modules: &[Module], from: u64, to: u64) -> Vec<Piece> {
    let Some(base) = module_at(from, modules).map(|m| m.base) else { return Vec::new() };
    let m = Snapshot { memory, moment: &Moment::new(0) };
    let Some((table, count)) = table(&m, base) else { return Vec::new() };
    let entry = |i: u32| entry_at(&m, table + 12 * i as u64);
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = (low + high) / 2;
        let Some(e) = entry(middle) else { return Vec::new() };
        if base + e.end as u64 <= from { low = middle + 1 } else { high = middle }
    }
    let in_reach = (low..count).map_while(entry).take_while(|e| base + (e.start as u64) < to);
    let piece = |e: Entry| {
        let is_start = m.bytes::<1>(base + e.info as u64).is_some_and(|[version]| version >> 3 & 4 == 0);
        Piece { start: base + e.start as u64, end: base + e.end as u64, is_start }
    };
    // A table that makes no sense could go on for ever.
    in_reach.take((to - from) as usize).map(piece).collect()
}

/// Outer None: this cannot be read. Inner None: the function has no entry, so it leaves the stack alone.
fn find_entry(m: &Snapshot, base: u64, at: u32) -> Option<Option<Entry>> {
    let (table, count) = table(m, base)?;
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = (low + high) / 2;
        let entry = entry_at(m, table + 12 * middle as u64)?;
        match () {
            _ if at < entry.start => high = middle,
            _ if at >= entry.end => low = middle + 1,
            _ => return Some(Some(entry)),
        }
    }
    Some(None)
}

const SP: usize = 4;

struct State {
    ip: u64,
    registers: [u64; 16],
}

impl State {
    /// Goes back to where the function was called, as if it returned now. None when that cannot be known.
    fn leave(&mut self, m: &Snapshot, modules: &[Module], is_first: bool) -> Option<()> {
        let module = module_at(self.ip, modules)?;
        // A caller stands behind its call, which may be the last thing in it.
        let at = (self.ip - module.base) as u32 - if is_first { 0 } else { 1 };
        match find_entry(m, module.base, at)? {
            Some(entry) => {
                let is_leaving = is_first && self.run_end(m, module.base, entry);
                if !is_leaving {
                    self.undo(m, module.base, entry, at)?;
                    self.pop_ip(m)?;
                }
            }
            None if is_first => self.pop_ip(m)?,
            // Whoever calls something has an entry.
            None => return None,
        }
        Some(())
    }

    /// A stack that makes no sense may hold any number.
    fn grow(&mut self, by: u64) {
        self.registers[SP] = self.registers[SP].wrapping_add(by);
    }

    fn pop(&mut self, m: &Snapshot) -> Option<u64> {
        let value = m.stack(self.registers[SP])?;
        self.grow(8);
        Some(value)
    }

    fn pop_ip(&mut self, m: &Snapshot) -> Option<()> {
        self.ip = self.pop(m)?;
        Some(())
    }

    /// In the last few instructions part of the work is undone already. Does the rest, if it is there.
    fn run_end(&mut self, m: &Snapshot, base: u64, entry: Entry) -> bool {
        let Some(code) = m.bytes::<64>(self.ip) else { return false };
        let mut now = State { ip: self.ip, registers: self.registers };
        let mut is_start = true;
        for i in &mut Decoder::with_ip(64, &code, self.ip, DecoderOptions::NONE) {
            let is_sp = i.op_count() > 0 && i.op_kind(0) == OpKind::Register && i.op0_register() == Register::RSP;
            let done = match i.mnemonic() {
                Mnemonic::Add if is_start && is_sp => i.try_immediate(1).ok().map(|n| {
                    now.registers[SP] = now.registers[SP].wrapping_add(n);
                }),
                Mnemonic::Lea
                    if is_start && is_sp && i.memory_base().is_gpr64() && i.memory_index() == Register::None =>
                {
                    let from = now.registers[i.memory_base().number()];
                    now.registers[SP] = from.wrapping_add(i.memory_displacement64());
                    Some(())
                }
                Mnemonic::Pop if i.op0_register().is_gpr64() => {
                    now.pop(m).map(|value| now.registers[i.op0_register().number()] = value)
                }
                Mnemonic::Ret => {
                    let is_done = now.pop_ip(m).is_some();
                    if is_done {
                        *self = now;
                    }
                    return is_done;
                }
                // Ends by going on in another function, which will return for it.
                Mnemonic::Jmp => {
                    let is_out = match i.op0_kind() {
                        OpKind::NearBranch64 => is_left_by_jump(m, base, entry, i.near_branch_target()),
                        // A jump table goes through a register or has an index.
                        OpKind::Memory => i.memory_base() == Register::RIP || !is_start,
                        _ => false,
                    };
                    let is_done = is_out && now.pop_ip(m).is_some();
                    if is_done {
                        *self = now;
                    }
                    return is_done;
                }
                _ => None,
            };
            if done.is_none() {
                return false;
            }
            is_start = false;
        }
        false
    }

    /// Undoes what the function did to the stack and to the registers that belong to its caller.
    fn undo(&mut self, m: &Snapshot, base: u64, mut entry: Entry, at: u32) -> Option<()> {
        let mut is_whole = false;
        for _ in 0..32 {
            let info = base + entry.info as u64;
            let [version, prologue, count, frame] = m.bytes::<4>(info)?;
            let flags = version >> 3;
            let mut codes = [0u16; 256];
            for (i, code) in codes.iter_mut().enumerate().take(count as usize) {
                *code = u16::from_le_bytes(m.bytes(info + 4 + 2 * i as u64)?);
            }
            let codes = &codes[..count as usize];
            // Halfway through its start only the first part has been done.
            let done = if is_whole { u32::MAX } else { at.checked_sub(entry.start)? };
            let (frame_register, frame_offset) = ((frame & 15) as usize, 16 * (frame >> 4) as u64);
            let sets_frame = |c: &u16| *c >> 8 & 15 == 3 && (*c & 0xff) as u32 <= done;
            let has_frame = frame_register != 0 && (done >= prologue as u32 || codes.iter().any(sets_frame));
            let saved_at = match has_frame {
                true => self.registers[frame_register].wrapping_sub(frame_offset),
                false => self.registers[SP],
            };
            let mut i = 0;
            while i < codes.len() {
                let (when, kind, more) = ((codes[i] & 0xff) as u32, codes[i] >> 8 & 15, (codes[i] >> 12) as usize);
                let next = |n: usize| codes.get(i + n).map(|c| *c as u64);
                let far = || Some(next(1)? | next(2)? << 16);
                let len = match kind {
                    0 | 2 | 3 | 10 => 1,
                    1 if more == 0 => 2,
                    4 | 6 | 8 => 2,
                    1 | 5 | 7 | 9 => 3,
                    _ => return None,
                };
                if when <= done {
                    match kind {
                        0 => self.registers[more] = self.pop(m)?,
                        1 => self.grow(if more == 0 { 8 * next(1)? } else { far()? }),
                        2 => self.grow(8 * more as u64 + 8),
                        3 => self.registers[SP] = self.registers[frame_register].wrapping_sub(frame_offset),
                        4 => self.registers[more] = m.stack(saved_at.wrapping_add(8 * next(1)?))?,
                        5 => self.registers[more] = m.stack(saved_at.wrapping_add(far()?))?,
                        // Windows itself broke in here. What was before is not a call.
                        10 => return None,
                        _ => {}
                    }
                }
                i += len;
            }
            if flags & 4 == 0 {
                return Some(());
            }
            // It goes on with the entry of the function that this is a piece of.
            entry = entry_at(m, info + 4 + 2 * (count as u64).next_multiple_of(2))?;
            is_whole = true;
        }
        None
    }
}
