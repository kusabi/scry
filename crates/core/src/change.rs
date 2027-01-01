//! Writes the script that leads a piece of the game's code to new code.
//!
//! [`look`] reads the code and says what stands in the way, [`Site::script`] writes the text. Such a script changes
//! a running game, so where no safe one can be written there is none, with the reason.

use crate::Memory;
use crate::address::{Context, describe, module_at};
use crate::asm::{assemble, register};
use crate::calls::{Piece, pieces};
use crate::code::{Disassembler, references_into, target};
use crate::process::{Module, Region};
use crate::scan::Progress;
use crate::script::{FAR_JUMP, length_alone};
use iced_x86::{
    Decoder, DecoderError, DecoderOptions, Encoder, FlowControl, Formatter, Instruction, IntelFormatter,
    MemorySizeOptions, Mnemonic, OpKind, Register,
};
use rayon::prelude::*;
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

/// How the script gets to the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// Searches for its bytes, so it may survive an update of the game.
    Bytes,
    /// Goes to a fixed address, and checks what is there.
    Address,
}

/// What [`look`] has to know about the game.
pub struct Game<'a> {
    pub memory: &'a dyn Memory,
    pub modules: Arc<Vec<Module>>,
    pub regions: &'a [Region],
    pub is_64: bool,
    /// Whether new memory can be made within 2 GB of an address.
    pub has_room: &'a dyn Fn(u64) -> bool,
}

/// Room for the new code.
pub const ROOM: usize = 0x1000;
/// A jump within 2 GB, and one to anywhere.
const SHORT: usize = 5;
const LONG: usize = 14;
/// No pattern gets longer than this.
const MOST: usize = 128;
/// Lines of code in the comment, before and after what is replaced.
const AROUND: usize = 6;

/// An instruction that has to make room for the jump.
struct Taken {
    offset: usize,
    text: String,
    copy: Copy,
}

/// How it gets into the new code.
enum Copy {
    /// By its text, which means the same there.
    Text,
    /// Its text is not something our assembler makes the same instruction of.
    Bytes(Vec<u8>),
    /// It counts from where it stands, or holds an address: worked out from the game when the script is turned on.
    Moved,
}

/// Code that a script can be written for.
pub struct Site {
    /// `"game.exe"+1A2B`
    pub place: String,
    /// What the user should know before turning the script on.
    pub warnings: Vec<String>,
    module: Option<Module>,
    address: u64,
    by: By,
    is_long: bool,
    /// The bytes that are replaced, with those that differ from build to build or run to run as None.
    known: Vec<Option<u8>>,
    /// Finds the code. Empty when it is found by its address.
    pattern: Vec<Option<u8>>,
    taken: Vec<Taken>,
    /// Nothing runs on from the last of them.
    is_end: bool,
    has_call: bool,
    /// The code as it is now, with whether the line is replaced.
    around: Vec<(bool, [String; 3])>,
}

/// The two halves of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Halves {
    pub enable: String,
    pub disable: String,
}

/// The names a script with this symbol gives to everyone: the symbol first.
pub fn names(name: &str) -> [String; 2] {
    ["", "_old"].map(|end| format!("{name}{end}"))
}

/// What the new memory and the places in it are called. Only the script itself knows these.
const LOCAL: [&str; 3] = ["cave", "code", "return"];

/// Those names, numbered when `text`, which the script is put into, has them already.
fn local_names(text: &str) -> [String; 3] {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
    let numbered = |n: u32| LOCAL.map(|name| if n == 1 { name.to_string() } else { format!("{name}{n}") });
    let is_free = |names: &[String; 3]| !names.iter().any(|name| words.contains(&name.as_str()));
    (1..1000).map(numbered).find(is_free).unwrap_or_else(|| numbered(1000))
}

/// Why this cannot be a symbol.
pub fn bad_name(name: &str) -> Option<&'static str> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    match name {
        "" => Some("a name is missing"),
        _ if LOCAL
            .iter()
            .any(|l| name.to_lowercase().strip_prefix(l).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))) =>
        {
            Some("the script uses this name for its new code")
        }
        _ if !name.chars().all(is_word) => Some("a name has only letters, digits and _"),
        _ if name.starts_with(|c: char| c.is_ascii_digit()) => Some("a name cannot start with a digit"),
        // The original refuses those too.
        _ if name.chars().all(|c| c.is_ascii_hexdigit()) => Some("this name could also be a number: add a _"),
        _ if register(name).is_some() => Some("this is a register"),
        _ => None,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn wild(bytes: &[Option<u8>]) -> String {
    bytes.iter().map(|b| b.map_or("??".into(), |b| format!("{b:02X}"))).collect::<Vec<_>>().join(" ")
}

fn decoder(is_64: bool, bytes: &[u8], at: u64) -> Decoder<'_> {
    Decoder::with_ip(if is_64 { 64 } else { 32 }, bytes, at, DecoderOptions::NONE)
}

/// Everything an instruction says, for comparing two of them.
fn exact(i: &Instruction) -> String {
    let mut formatter = IntelFormatter::new();
    formatter.options_mut().set_memory_size_options(MemorySizeOptions::Always);
    let mut out = String::new();
    formatter.format(i, &mut out);
    out
}

fn is_branch(i: &Instruction) -> bool {
    matches!(i.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64)
}

/// Nothing runs on from here to the next instruction.
fn ends(i: &Instruction) -> bool {
    use FlowControl as F;
    matches!(i.flow_control(), F::Return | F::UnconditionalBranch | F::IndirectBranch | F::Exception)
}

/// Only fills the room between functions.
fn is_filler(i: &Instruction) -> bool {
    matches!(i.mnemonic(), Mnemonic::Int3 | Mnemonic::Nop)
}

/// The bytes of an instruction that hold an address or a distance, which the next build of the game changes.
fn varying(d: &Decoder, i: &Instruction, is_address: &dyn Fn(u64) -> bool) -> Vec<Range<usize>> {
    let c = d.get_constant_offsets(i);
    let mut out = Vec::new();
    if c.has_displacement() && c.displacement_size() >= 4 {
        // Such as gs:[60], which belongs to Windows.
        let is_thread = matches!(i.memory_segment(), Register::FS | Register::GS);
        let at = i.memory_displacement64();
        let at = if d.bitness() == 64 { at } else { at & 0xffff_ffff };
        if i.is_ip_rel_memory_operand() || !is_thread && is_address(at) {
            out.push(c.displacement_offset()..c.displacement_offset() + c.displacement_size());
        }
    }
    if c.has_immediate() && c.immediate_size() >= 4 {
        let place = c.immediate_offset()..c.immediate_offset() + c.immediate_size();
        let value = (0..i.op_count()).find_map(|n| i.try_immediate(n).ok());
        if is_branch(i) || value.is_some_and(is_address) {
            out.push(place);
        }
    }
    out
}

struct Nothing;

impl Memory for Nothing {
    fn read(&self, _: u64, _: &mut [u8]) -> bool {
        false
    }
}

/// Whether the text makes an instruction again that does the same.
fn is_faithful(text: &str, i: &Instruction, is_64: bool) -> bool {
    let context =
        Context { memory: &Nothing, modules: &[], pointer_size: if is_64 { 8 } else { 4 }, symbol: &|_| None };
    let elsewhere = beside(i.ip());
    let Ok(bytes) = assemble(text, elsewhere, is_64, 0, &|t| context.eval(t)) else { return false };
    let mut d = decoder(is_64, &bytes, elsewhere);
    let again = d.decode();
    !d.can_decode() && !again.is_invalid() && exact(&again) == exact(i)
}

/// Some place where new memory could be.
fn beside(at: u64) -> u64 {
    at.checked_sub(0x100_0000).unwrap_or(at + 0x100_0000) & !0xffff
}

/// Whether an instruction starts here, by whether those before it end here.
fn is_start(memory: &dyn Memory, is_64: bool, at: u64, piece: Option<&Piece>) -> bool {
    let from = |start: u64| {
        let bytes = memory.read_vec(start, (at - start) as usize)?;
        let mut d = decoder(is_64, &bytes, start);
        while d.can_decode() {
            if d.decode().is_invalid() {
                // What is no code at all says nothing about the code after it.
                return (d.last_error() == DecoderError::NoMoreBytes).then_some(false);
            }
        }
        Some(true)
    };
    // The start of a function is certain, but there may be tables in its code.
    if let Some(piece) = piece.filter(|p| at - p.start < 1 << 20)
        && from(piece.start) == Some(true)
    {
        return true;
    }
    // Elsewhere a function is what comes at a multiple of 16, after bytes that only fill or none at all.
    let is_apart = |at: &u64| {
        let mut before = [0];
        !memory.read(at.wrapping_sub(1), &mut before) || matches!(before[0], 0x90 | 0xcc)
    };
    let above = (0..256).map_while(|n| (at & !15).checked_sub(16 * n)).find(is_apart);
    if above.is_some_and(|start| from(start) == Some(true)) {
        return true;
    }
    let votes: Vec<bool> = (1..=48.min(at)).filter_map(|n| from(at - n)).collect();
    let yes = votes.iter().filter(|v| **v).count();
    yes * 2 >= votes.len()
}

/// Reads the code at an address, and what else in the game has to do with it.
pub fn look(game: &Game, at: u64, by: By, jump_is_long: Option<bool>, progress: &Progress) -> Result<Site, String> {
    let Game { memory, regions, is_64, .. } = *game;
    let modules = &*game.modules;
    let name = |at: u64| describe(at, modules).replace('"', "");
    let is_code = regions.iter().any(|r| r.executable && at >= r.base && at - r.base < r.size);
    if !is_code {
        return Err(format!("there is no code at {}", name(at)));
    }
    let module = module_at(at, modules).cloned();
    if let Some(m) = &module
        && modules.iter().find(|o| o.name.eq_ignore_ascii_case(&m.name)).is_some_and(|first| first.base != m.base)
    {
        return Err(format!("the game has two modules called {}, so a script could mean the other one", m.name));
    }
    let is_long = is_64 && jump_is_long.unwrap_or_else(|| !(game.has_room)(at));
    let need = if is_long { LONG } else { SHORT };

    let mut bytes = vec![0; MOST];
    let failed = memory.read_parts(at, &mut bytes);
    bytes.truncate(failed.first().map_or(MOST, |f| f.start));
    let known_pieces = if is_64 { pieces(memory, modules, at, at + MOST as u64) } else { Vec::new() };
    let piece = known_pieces.iter().find(|p| p.start <= at && at < p.end);
    if !is_start(memory, is_64, at, piece) {
        return Err(format!("{} is in the middle of an instruction", name(at)));
    }

    // In code from a file, addresses are those of files. Elsewhere anything that can be read may be one.
    let is_address = |v: u64| match module {
        Some(_) => module_at(v, modules).is_some(),
        None => v >= 0x10000 && regions.iter().any(|r| v >= r.base && v - r.base < r.size),
    };

    // The instructions that make room.
    let mut d = decoder(is_64, &bytes, at);
    let (mut taken, mut len, mut is_end): (Vec<(Instruction, bool)>, usize, bool) = (Vec::new(), 0, false);
    let mut disassembler = Disassembler::new(is_64, game.modules.clone());
    while len < need {
        let i = d.decode();
        if i.is_invalid() {
            return Err(format!("the bytes at {} are no code", name(at + len as u64)));
        }
        let is_other = known_pieces.iter().any(|p| p.is_start && p.start > at && p.start < i.next_ip());
        if is_other || is_end && !is_filler(&i) {
            return Err(format!(
                "there is no room for a jump: the code ends after {len} of the {need} bytes it takes, and what comes \
                 then belongs to something else. Start at an instruction before this one"
            ));
        }
        if taken.is_empty() && i.mnemonic() == Mnemonic::Int3 {
            return Err(format!("the bytes at {} only fill the room between functions", name(at)));
        }
        taken.push((i, is_end));
        len += i.len();
        // A piece may be cut in two where code runs on.
        let runs_on = known_pieces.iter().any(|p| !p.is_start && p.start == i.next_ip());
        is_end |= ends(&i) || piece.is_some_and(|p| i.next_ip() >= p.end) && !runs_on;
    }
    let end = at + len as u64;
    let mut warnings = Vec::new();
    let lines = disassembler.lines(memory, at, taken.len());
    let (mut out, mut has_call) = (Vec::new(), false);
    for ((i, is_padding), line) in taken.iter().zip(&lines) {
        if *is_padding {
            continue;
        }
        let text = line.text();
        let ip = i.ip();
        let relative = is_branch(i) || i.is_ip_rel_memory_operand();
        let own = target(i).filter(|to| (at..end).contains(to));
        if own.is_some_and(|to| to != at || !is_branch(i)) {
            return Err(format!("\"{text}\" at {} works with the very bytes that are replaced", name(ip)));
        }
        if i.flow_control() == FlowControl::Call && asks_for_place(memory, is_64, i) {
            return Err(format!("\"{text}\" at {} is there to find out where it stands, so it cannot move", name(ip)));
        }
        if module.is_some() && i.mnemonic() == Mnemonic::Jmp && leads_out(memory, modules, i) {
            return Err(format!(
                "the code at {} already jumps out of the game's own files: a cheat seems to be on here. Turn it off first",
                name(ip)
            ));
        }
        if relative && is_long {
            return Err(format!(
                "there is no free memory within 2 GB, and \"{text}\" at {} cannot go further away than that",
                name(ip)
            ));
        }
        let is_moved = relative || !varying(&d, i, &is_address).is_empty();
        if is_moved {
            let mut moved = *i;
            moved.as_near_branch();
            let mut encoder = Encoder::new(if is_64 { 64 } else { 32 });
            if encoder.encode(&moved, beside(ip)).is_err() {
                return Err(format!("\"{text}\" at {} does not reach far enough to work from new memory", name(ip)));
            }
        }
        if matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall) {
            has_call = true;
            let mut about = format!("Among what is replaced is \"{text}\".");
            if i.next_ip() != end {
                about += " If the game is inside that call just when you turn the script on, it crashes. Better start \
                          after the call, if that will do.";
            }
            if is_64 {
                about += " An error thrown in it, which the game means to catch, ends the game while the script is on.";
            }
            if i.next_ip() != end || is_64 {
                warnings.push(about);
            }
        }
        let offset = (ip - at) as usize;
        let copy = match () {
            _ if is_moved => Copy::Moved,
            _ if is_faithful(&text, i, is_64) => Copy::Text,
            _ => Copy::Bytes(line.bytes.clone()),
        };
        out.push(Taken { offset, text, copy });
    }

    // As much as there may be in the pattern, and where its instructions end.
    let mut pattern: Vec<Option<u8>> = Vec::new();
    let mut stops = Vec::new();
    let mut d = decoder(is_64, &bytes, at);
    while d.can_decode() {
        let i = d.decode();
        if i.is_invalid() {
            break;
        }
        let from = pattern.len();
        pattern.extend(bytes[from..from + i.len()].iter().map(|b| Some(*b)));
        for part in varying(&d, &i, &is_address) {
            pattern[from + part.start..from + part.end].fill(None);
        }
        stops.push(pattern.len());
    }
    let known = pattern[..len].to_vec();
    if by == By::Bytes {
        let masked: Vec<(u8, u8)> = pattern.iter().map(|b| b.map_or((0, 0), |b| (b, 0xff))).collect();
        let places = match &module {
            Some(m) => vec![(m.base, m.base + m.size)],
            None => regions.iter().map(|r| (r.base, r.base + r.size)).collect(),
        };
        progress.total.store(places.iter().map(|p| p.1 - p.0).sum(), Relaxed);
        let alone = length_alone(memory, &places, &masked, len, at, progress);
        let stop = alone.and_then(|n| stops.into_iter().find(|s| *s >= n));
        let stop = stop.ok_or_else(|| {
            format!(
                "the same {} bytes are in the game more than once. Find it by its address, or start elsewhere",
                pattern.len()
            )
        })?;
        pattern.truncate(stop);
    } else {
        pattern.clear();
        if module.is_none() {
            warnings.push("This code is not from a file of the game, so next time it will be somewhere else.".into());
        }
    }
    if progress.cancel.load(Relaxed) {
        return Err("cancelled".into());
    }

    // Who else comes here, but not to the start. Nothing can come to bytes that only fill.
    let inner: Vec<u64> = taken.iter().filter(|t| !t.1).map(|t| t.0.ip()).filter(|ip| *ip != at).collect();
    let is_own = |r: &&Region| match &module {
        Some(m) => r.base < m.base + m.size && r.base + r.size > m.base,
        None => r.base <= at && at - r.base < r.size,
    };
    let own: Vec<Region> = regions.iter().filter(is_own).copied().collect();
    let cancelled = || progress.cancel.load(Relaxed);
    let mut from: Vec<(u64, u64)> = references_into(memory, &own, is_64, at + 1..end, &cancelled);
    from.retain(|(ip, to)| !(at..end).contains(ip) && inner.contains(to));
    for (ip, to) in from.iter().take(3) {
        warnings.push(format!(
            "The code at {} uses {}, in the middle of what is replaced. Once it gets there the game will likely \
             crash: change the code at another place.",
            name(*ip),
            name(*to)
        ));
    }
    if from.len() > 3 {
        warnings.push(format!("So does the code at {} more places.", from.len() - 3));
    }
    if let Some(m) = &module {
        for to in listed(memory, &own, m, is_64, &inner) {
            warnings.push(format!(
                "A list of addresses in the game, probably of a switch, has {} in it, in the middle of what is \
                 replaced. Once the code jumps there the game will likely crash: change the code at another place.",
                name(to)
            ));
        }
    }
    if cancelled() {
        return Err("cancelled".into());
    }

    let first = disassembler.back(memory, at, AROUND);
    let around = disassembler.lines_cut(memory, first, &[at, end], AROUND * 2 + taken.len());
    let after = around.iter().position(|l| l.address >= end).map_or(around.len(), |n| (n + AROUND).min(around.len()));
    let around =
        around[..after].iter().map(|l| ((at..end).contains(&l.address), [name(l.address), hex(&l.bytes), l.text()]));
    Ok(Site {
        place: describe(at, modules),
        warnings,
        module,
        address: at,
        by,
        is_long,
        known,
        pattern,
        taken: out,
        is_end,
        has_call,
        around: around.collect(),
    })
}

/// A call only for the address after it: to there, or to code that hands it back at once.
fn asks_for_place(memory: &dyn Memory, is_64: bool, i: &Instruction) -> bool {
    let Some(to) = target(i).filter(|_| is_branch(i)) else { return false };
    let sp = if is_64 { Register::RSP } else { Register::ESP };
    let mut bytes = [0; 5];
    to == i.next_ip()
        || memory.read(to, &mut bytes) && {
            let mut d = decoder(is_64, &bytes, to);
            let first = d.decode();
            first.mnemonic() == Mnemonic::Mov
                && first.op1_kind() == OpKind::Memory
                && first.memory_base() == sp
                && first.memory_displacement64() == 0
                && d.decode().mnemonic() == Mnemonic::Ret
        }
}

/// Whether a jump goes where no file of the game is, as the one of a script does.
fn leads_out(memory: &dyn Memory, modules: &[Module], i: &Instruction) -> bool {
    let to = match target(i) {
        Some(to) if is_branch(i) => Some(to),
        // Through an address right after it.
        Some(to) if to == i.next_ip() => {
            memory.read_vec(to, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()))
        }
        _ => None,
    };
    to.is_some_and(|to| module_at(to, modules).is_none())
}

/// Which of these addresses are in a table to jump by: among others that lie close.
fn listed(memory: &dyn Memory, regions: &[Region], module: &Module, is_64: bool, wanted: &[u64]) -> Vec<u64> {
    const PIECE: u64 = 1 << 20;
    if wanted.is_empty() {
        return Vec::new();
    }
    // 64-bit programs count from their start.
    let base = if is_64 { module.base } else { 0 };
    let numbers: Vec<u32> = wanted.iter().map(|w| (w - base) as u32).collect();
    let (low, high) = (numbers[0], numbers[numbers.len() - 1]);
    let is_near =
        |n: Option<&u32>| n.is_some_and(|n| *n != low && n.abs_diff(low) < 0x4000 && *n > 0xffff.min(low / 2));
    let ranges = regions.iter().map(|r| (r.base.max(module.base), (r.base + r.size).min(module.base + module.size)));
    let parts: Vec<(u64, u64)> =
        ranges.flat_map(|(a, b)| (a..b).step_by(PIECE as usize).map(move |at| (at, PIECE.min(b - at)))).collect();
    let mut found: Vec<u64> = parts
        .par_iter()
        .flat_map_iter(|&(at, len)| {
            let mut bytes = vec![0; len as usize];
            memory.read_parts(at, &mut bytes);
            let all: Vec<u32> = bytes.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            let hits = (0..all.len()).filter(|n| (low..=high).contains(&all[*n]) && numbers.contains(&all[*n]));
            let hits =
                hits.filter(|n| is_near(all.get(n + 1)) || n.checked_sub(1).is_some_and(|n| is_near(all.get(n))));
            hits.map(|n| base + all[n] as u64).collect::<Vec<_>>()
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

impl Site {
    /// How many bytes make room for the jump.
    pub fn size(&self) -> usize {
        self.known.len()
    }

    /// Written the way the original wants it too.
    pub fn script(&self, name: &str) -> Halves {
        self.script_in(name, "")
    }

    /// The same, to be put into `text`.
    pub fn script_in(&self, name: &str, text: &str) -> Halves {
        let [name, old] = names(name);
        let [new, code, back] = local_names(text);
        let (size, room) = (self.size(), ROOM);
        let is_kept = self.known.contains(&None);
        // Where it is while it is being turned on, and so many bytes after that.
        let at = |n: usize| match (self.by, &self.module, n) {
            (By::Bytes, _, 0) => name.clone(),
            (By::Bytes, _, n) => format!("{name}+{n:X}"),
            (By::Address, Some(m), n) => format!("\"{}\"+{:X}", m.name, self.address - m.base + n as u64),
            (By::Address, None, n) => format!("{:X}", self.address + n as u64),
        };
        let near = if self.is_long { String::new() } else { format!(", {}", at(0)) };
        let mut on = String::new();
        let mut put = |line: String| _ = writeln!(on, "{line}");
        match (self.by, &self.module) {
            (By::Bytes, Some(m)) => {
                let is_plain = m.name.chars().all(|c| c.is_ascii_alphanumeric() || "_-. ".contains(c));
                let module = if is_plain { m.name.clone() } else { format!("\"{}\"", m.name) };
                put(format!("aobscanmodule({name}, {module}, {})", wild(&self.pattern)));
            }
            (By::Bytes, None) => put(format!("aobscan({name}, {})", wild(&self.pattern))),
            (By::Address, _) => {
                // Only what never differs, piece by piece.
                let mut from = 0;
                for part in self.known.split(Option::is_none) {
                    if !part.is_empty() {
                        put(format!("assert({}, {})", at(from), wild(part)));
                    }
                    from += part.len() + 1;
                }
                put(format!("label({name})"));
            }
        }
        put(format!("alloc({new}, ${room:X}{near})"));
        if is_kept {
            put(format!("alloc({old}, {}{near})", 64));
        }
        put(format!("label({code})"));
        put(format!("label({back})"));
        put(format!("registersymbol({name})"));
        if is_kept {
            put(format!("registersymbol({old})\n"));
            put(format!("{old}:"));
            put(format!("  readmem({}, {size})", at(0)));
        }
        put(format!("\n{new}:"));
        put("  // Your own code goes here. It runs before the game's own, which follows.\n".into());
        put(format!("{code}:"));
        for taken in &self.taken {
            match &taken.copy {
                Copy::Text => put(format!("  {}", taken.text)),
                Copy::Bytes(bytes) => put(format!("  db {} // {}", hex(bytes), taken.text)),
                Copy::Moved => put(format!("  reassemble({}) // {}", at(taken.offset), taken.text)),
            }
        }
        if !self.is_end {
            put(format!("  jmp {back}"));
        }
        put(format!("\n{}:", at(0)));
        if self.by == By::Address {
            put(format!("{name}:"));
        }
        let jump = if self.is_long { LONG } else { SHORT };
        match self.is_long {
            true => put(format!("  db {} // jmp {new}\n  dq {new}", hex(&FAR_JUMP))),
            false => put(format!("  jmp {new}")),
        }
        let mut left = size - jump;
        while left > 0 {
            put(format!("  nop {}", left.min(9)));
            left -= left.min(9);
        }
        put(format!("{back}:"));

        let mut off = String::new();
        let mut put = |line: String| _ = writeln!(off, "{line}");
        put(format!("{name}:"));
        match is_kept {
            true => put(format!("  readmem({old}, {size})\n")),
            false => put(format!("  db {}\n", wild(&self.known))),
        }
        put(format!("unregistersymbol({name})"));
        if is_kept {
            put(format!("unregistersymbol({old})"));
        }
        match self.has_call {
            true => put(format!("// {new} stays: the game may be inside its call, and comes back there.")),
            false => put(format!("dealloc({new})")),
        }
        if is_kept {
            put(format!("dealloc({old})"));
        }
        put("\n// The original code. Lines with > are replaced.".into());
        let widest = |part: usize| self.around.iter().map(|l| l.1[part].len()).max().unwrap_or(0);
        let (places, bytes) = (widest(0), widest(1));
        for (is_taken, [place, hex, text]) in &self.around {
            put(format!("// {} {place:places$}  {hex:bytes$}  {text}", if *is_taken { '>' } else { ' ' }));
        }
        Halves { enable: on, disable: off }
    }
}

/// A name to start with, for a symbol at this address.
pub fn suggested_name(at: u64, module: Option<&Module>) -> String {
    format!("change_{:X}", module.map_or(at, |m| at - m.base))
}
