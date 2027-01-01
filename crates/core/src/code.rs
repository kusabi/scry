//! Disassembly, and finding the code that uses an address.

use crate::Memory;
use crate::address::module_at;
use crate::process::{Module, Region};
use crate::symbols::Symbols;
use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Formatter, FormatterOutput, FormatterTextKind, Instruction,
    InstructionInfoFactory, IntelFormatter, OpAccess, OpKind, Register, SymbolResolver, SymbolResult, UsedMemory,
};
use rayon::prelude::*;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Mnemonic,
    Register,
    Number,
    /// An address, by name where it has one.
    Address,
    Keyword,
    Plain,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub address: u64,
    pub bytes: Vec<u8>,
    pub tokens: Vec<(Token, String)>,
    /// Where it jumps or calls to, or the fixed address it reads or writes.
    pub target: Option<u64>,
    pub is_branch: bool,
    /// Nothing runs on from here to the next line.
    pub ends_flow: bool,
}

impl Line {
    pub fn text(&self) -> String {
        self.tokens.iter().map(|t| t.1.as_str()).collect()
    }
}

struct Names(Arc<Vec<Module>>, Option<Arc<Symbols>>);

impl SymbolResolver for Names {
    fn symbol(&mut self, _: &Instruction, _: u32, _: Option<u32>, address: u64, _: u32) -> Option<SymbolResult<'_>> {
        let m = module_at(address, &self.0)?;
        let own = self.1.as_ref().filter(|s| s.is_shown()).and_then(|s| s.name(address));
        let text = own.unwrap_or_else(|| format!("{}+{:X}", m.name, address - m.base));
        Some(SymbolResult::with_string(address, text))
    }
}

struct Tokens<'a>(&'a mut Vec<(Token, String)>);

impl FormatterOutput for Tokens<'_> {
    fn write(&mut self, text: &str, kind: FormatterTextKind) {
        use FormatterTextKind as K;
        let token = match kind {
            K::Mnemonic | K::Prefix => Token::Mnemonic,
            K::Register => Token::Register,
            K::Number => Token::Number,
            K::LabelAddress | K::FunctionAddress | K::Label | K::Function | K::Data => Token::Address,
            K::Keyword => Token::Keyword,
            _ => Token::Plain,
        };
        match self.0.last_mut() {
            Some(last) if last.0 == token => last.1.push_str(text),
            _ => self.0.push((token, text.into())),
        }
    }
}

pub struct Disassembler {
    pub(crate) is_64: bool,
    pub(crate) modules: Arc<Vec<Module>>,
    formatter: IntelFormatter,
}

fn decoder(bytes: &[u8], address: u64, is_64: bool) -> Decoder<'_> {
    Decoder::with_ip(if is_64 { 64 } else { 32 }, bytes, address, DecoderOptions::NONE)
}

/// The fixed address an instruction jumps to or uses.
pub(crate) fn target(i: &Instruction) -> Option<u64> {
    if i.is_invalid() {
        return None;
    }
    for op in i.op_kinds() {
        match op {
            OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64 => return Some(i.near_branch_target()),
            OpKind::Memory if i.is_ip_rel_memory_operand() => return Some(i.ip_rel_memory_address()),
            OpKind::Memory if i.memory_base() == iced_x86::Register::None && i.memory_displ_size() >= 4 => {
                return Some(i.memory_displacement64());
            }
            _ => {}
        }
    }
    None
}

fn formatter(names: Names) -> IntelFormatter {
    let mut formatter = IntelFormatter::with_options(Some(Box::new(names)), None);
    let o = formatter.options_mut();
    o.set_hex_prefix("");
    o.set_hex_suffix("");
    o.set_add_leading_zero_to_hex_numbers(false);
    o.set_branch_leading_zeros(false);
    o.set_space_after_operand_separator(true);
    o.set_rip_relative_addresses(false);
    o.set_small_hex_numbers_in_decimal(false);
    formatter
}

impl Disassembler {
    pub fn new(is_64: bool, modules: Arc<Vec<Module>>) -> Self {
        let formatter = formatter(Names(modules.clone(), None));
        Disassembler { is_64, modules, formatter }
    }

    /// With addresses that have a name shown by it: for code that is only read, not assembled again into a file.
    pub fn named(self, symbols: Arc<Symbols>) -> Self {
        Self { formatter: formatter(Names(self.modules.clone(), Some(symbols))), ..self }
    }
    /// `count` instructions from `address` on. Bytes that cannot be read end the list.
    pub fn lines(&mut self, memory: &dyn Memory, address: u64, count: usize) -> Vec<Line> {
        self.read(memory, address, count * 15, count)
    }

    /// As `lines`, but one of them starts at each of `cuts`, which are in order and after `address`, if it
    /// comes that far. An instruction that would run over such a place is shown as bytes.
    pub(crate) fn lines_cut(&mut self, memory: &dyn Memory, address: u64, cuts: &[u64], count: usize) -> Vec<Line> {
        let mut out = Vec::new();
        let mut from = address;
        for cut in cuts {
            out.extend(self.read(memory, from, (cut - from) as usize, count - out.len()));
            let end = out.last().map(|l: &Line| l.address + l.bytes.len() as u64);
            if out.len() == count || end != Some(*cut) {
                return out;
            }
            from = *cut;
        }
        out.extend(self.lines(memory, from, count - out.len()));
        out
    }

    /// At most `count` instructions in `length` bytes.
    fn read(&mut self, memory: &dyn Memory, address: u64, length: usize, count: usize) -> Vec<Line> {
        let mut bytes = vec![0; length];
        let failed = memory.read_parts(address, &mut bytes);
        bytes.truncate(failed.first().map_or(bytes.len(), |f| f.start));
        let mut decoder = decoder(&bytes, address, self.is_64);
        let mut out = Vec::with_capacity(count);
        while out.len() < count && decoder.can_decode() {
            let at = decoder.position();
            let mut i = decoder.decode();
            let mut tokens = Vec::new();
            if i.is_invalid() {
                // Show the byte itself and go on after it.
                let _ = decoder.set_position(at + 1);
                decoder.set_ip(address + at as u64 + 1);
                i.set_len(1);
                tokens.push((Token::Mnemonic, "db ".into()));
                tokens.push((Token::Number, format!("{:02X}", bytes[at])));
            } else {
                self.formatter.format(&i, &mut Tokens(&mut tokens));
            }
            let branch = matches!(
                i.flow_control(),
                FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch | FlowControl::Call
            );
            out.push(Line {
                address: address + at as u64,
                bytes: bytes[at..at + i.len()].to_vec(),
                tokens,
                target: target(&i),
                is_branch: branch && !i.is_invalid(),
                ends_flow: matches!(
                    i.flow_control(),
                    FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch
                ),
            });
        }
        out
    }

    /// The start of the instruction `count` places before `address`.
    ///
    /// x86 cannot be read backwards. Decoding from a bit earlier falls into step with
    /// the real instructions after a few, so the most common way to arrive wins.
    pub fn back(&self, memory: &dyn Memory, address: u64, count: usize) -> u64 {
        let want = (count * 15 + 64).min(address as usize);
        let mut bytes = vec![0; want];
        let start = address - want as u64;
        let failed = memory.read_parts(start, &mut bytes);
        let skip = failed.last().map_or(0, |f| f.end);
        // Nearby starts first agree on where the last instructions begin.
        let mut at = address;
        for _ in 0..count {
            let end = (at - start) as usize;
            if end <= skip {
                break;
            }
            let from = end.saturating_sub(48).max(skip);
            let mut votes: Vec<(u64, u32)> = Vec::new();
            for first in from..end {
                if let Some(before) = arrives(&bytes[first..end], start + first as u64, self.is_64) {
                    match votes.iter_mut().find(|v| v.0 == before) {
                        Some(vote) => vote.1 += 1,
                        None => votes.push((before, 1)),
                    }
                }
            }
            at = votes.iter().max_by_key(|v| v.1).map_or(at - 1, |v| v.0);
        }
        at
    }
}

/// Decodes to the end of the bytes. The start of the last instruction, if it ends right there.
fn arrives(bytes: &[u8], address: u64, is_64: bool) -> Option<u64> {
    let mut decoder = decoder(bytes, address, is_64);
    let mut i = Instruction::default();
    let mut last = None;
    while decoder.can_decode() {
        decoder.decode_out(&mut i);
        if i.is_invalid() {
            return None;
        }
        last = Some(i.ip());
    }
    last
}

/// Every instruction in executable memory that jumps to, calls, reads or writes `wanted`.
pub fn references(
    memory: &dyn Memory,
    regions: &[Region],
    is_64: bool,
    wanted: u64,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<u64> {
    let found = references_into(memory, regions, is_64, wanted..wanted.saturating_add(1), cancelled);
    found.into_iter().map(|f| f.0).collect()
}

/// As `references`, for any address in a range. Each with the address that it uses.
pub fn references_into(
    memory: &dyn Memory,
    regions: &[Region],
    is_64: bool,
    wanted: Range<u64>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<(u64, u64)> {
    const PIECE: usize = 1 << 20;
    const BEFORE: usize = 64;
    let mut pieces = Vec::new();
    for r in regions.iter().filter(|r| r.executable) {
        for at in (0..r.size).step_by(PIECE) {
            pieces.push((r.base, r.base + at, PIECE.min((r.size - at) as usize), r.base + r.size));
        }
    }
    let size = wanted.end.wrapping_sub(wanted.start) as i64;
    let mut found: Vec<(u64, u64)> = pieces
        .par_iter()
        .flat_map_iter(|&(region, base, len, region_end)| {
            let mut hits = Vec::new();
            if cancelled() {
                return hits;
            }
            let start = base.saturating_sub(BEFORE as u64).max(region);
            let end = (base + len as u64 + 16).min(region_end);
            let mut bytes = vec![0; (end - start) as usize];
            memory.read_parts(start, &mut bytes);
            let first = (base - start) as usize;
            for at in first..first + len {
                let next = start + at as u64;
                // Short jumps: one byte, always last.
                let short = bytes.get(at).is_some_and(|b| {
                    wanted.contains(&next.wrapping_add(1).wrapping_add(*b as i8 as u64))
                        && at > 0
                        && matches!(bytes[at - 1], 0x70..=0x7f | 0xeb | 0xe0..=0xe3)
                });
                let long = bytes.get(at..at + 4).is_some_and(|b| {
                    let raw = i32::from_le_bytes(b.try_into().unwrap());
                    let relative = wanted.start.wrapping_sub(next.wrapping_add(raw as i64 as u64)) as i64;
                    // After the four bytes comes at most a four byte constant.
                    let fixed =
                        wanted.contains(&(raw as u32 as u64)) || (is_64 && wanted.contains(&(raw as i64 as u64)));
                    (4 - size + 1..=8).contains(&relative) || fixed
                });
                if (short || long)
                    && let Some(hit) = instruction_over(&bytes, start, at, is_64, &wanted)
                {
                    hits.push(hit);
                }
            }
            hits
        })
        .collect();
    found.par_sort_unstable();
    found.dedup();
    found
}

/// The instruction that holds the bytes at `at` and uses `wanted`. Where several
/// readings are possible, the one that the code before it leads to.
fn instruction_over(bytes: &[u8], start: u64, at: usize, is_64: bool, wanted: &Range<u64>) -> Option<(u64, u64)> {
    let mut options = Vec::new();
    for first in at.saturating_sub(11)..at {
        let window = &bytes[first..bytes.len().min(first + 15)];
        let i = decoder(window, start + first as u64, is_64).decode();
        if !i.is_invalid()
            && first + i.len() > at
            && let Some(to) = target(&i).filter(|to| wanted.contains(to))
        {
            options.push((first, to));
        }
    }
    let votes = |first: usize| {
        let from = first.saturating_sub(48);
        (from..first).filter(|f| arrives(&bytes[*f..first], start + *f as u64, is_64).is_some()).count()
    };
    let (first, to) = options.into_iter().max_by_key(|o| (votes(o.0), std::cmp::Reverse(o.0)))?;
    Some((start + first as u64, to))
}

/// What an instruction does with memory, other than putting things on the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryUse {
    pub reads: bool,
    pub writes: bool,
}

/// Each place that an instruction uses, unless that is only to put things on the stack.
pub fn memory_uses(i: &Instruction) -> Vec<(UsedMemory, MemoryUse)> {
    let mut factory = InstructionInfoFactory::new();
    let all = factory.info(i).used_memory();
    let on_stack = |m: &UsedMemory| matches!(m.base(), Register::RSP | Register::ESP);
    let only_stack = all.iter().all(on_stack);
    let uses = all.iter().filter(|m| only_stack || !on_stack(m)).map(|m| {
        use OpAccess as A;
        let reads = matches!(m.access(), A::Read | A::CondRead | A::ReadWrite | A::ReadCondWrite);
        let writes = matches!(m.access(), A::Write | A::CondWrite | A::ReadWrite | A::ReadCondWrite);
        (*m, MemoryUse { reads, writes })
    });
    uses.filter(|(_, does)| does.reads || does.writes).collect()
}

fn memory_use(i: &Instruction) -> MemoryUse {
    let all = memory_uses(i);
    MemoryUse { reads: all.iter().any(|u| u.1.reads), writes: all.iter().any(|u| u.1.writes) }
}

/// The instruction that has just used memory, for a thread that now stands at `ip`. `counter` is
/// its (r)cx: a repeated instruction stays where it is until that is zero. None for a jump or call
/// through memory: nothing at `ip` tells where it came from.
pub fn instruction_before(memory: &dyn Memory, ip: u64, is_64: bool, counter: u64) -> Option<(u64, MemoryUse)> {
    let decode = |at: u64| {
        let mut bytes = vec![0; 15];
        let failed = memory.read_parts(at, &mut bytes);
        bytes.truncate(failed.first().map_or(bytes.len(), |f| f.start));
        let i = decoder(&bytes, at, is_64).decode();
        (!i.is_invalid()).then_some(i)
    };
    if counter != 0
        && let Some(i) = decode(ip)
        && i.is_string_instruction()
        && (i.has_rep_prefix() || i.has_repne_prefix())
    {
        return Some((ip, memory_use(&i)));
    }
    let at = Disassembler::new(is_64, Default::default()).back(memory, ip, 1);
    let does = memory_use(&decode(at)?);
    (does.reads || does.writes).then_some((at, does))
}
