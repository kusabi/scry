//! A module's code, read once: what calls, jumps to or uses each place of the module, and the texts it uses.
//! The original calls this Dissect code.
//!
//! Code of other modules hardly ever names a place of this one directly (it goes through a table of pointers),
//! but code made while the game runs does, so that is still searched every time.

use crate::Memory;
use crate::address::module_at;
use crate::calls::pieces;
use crate::code::{references_into, target};
use crate::process::{Module, Region};
use iced_x86::{Decoder, DecoderOptions, Instruction, OpKind};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

/// Code is read so much at a time, several of these side by side.
const PIECE: u64 = 1 << 18;
/// Read before a piece, to be in step with the instructions by the time it starts.
const BEFORE: u64 = 64;
/// Shorter runs of letters are more often chance than text.
const SHORTEST: usize = 4;
/// No more of a text is kept.
const LONGEST: usize = 200;

pub struct ModuleCode {
    pub module: Module,
    is_64: bool,
    /// What is used and by which instruction, both from the base of the module. In order.
    refs: Vec<(u32, u32)>,
    /// Texts that the code uses, by where they are. In order.
    texts: Vec<(u32, Box<str>)>,
}

/// What an instruction uses: where it goes or what it reads or writes, and a number that may be an address.
fn used(i: &Instruction) -> [Option<u64>; 2] {
    let number = i.op_kinds().find_map(|op| match op {
        OpKind::Immediate32 => Some(i.immediate32() as u64),
        OpKind::Immediate64 => Some(i.immediate64()),
        _ => None,
    });
    [target(i), number]
}

fn decoder(bytes: &[u8], address: u64, is_64: bool) -> Decoder<'_> {
    Decoder::with_ip(if is_64 { 64 } else { 32 }, bytes, address, DecoderOptions::NONE)
}

impl ModuleCode {
    /// Goes through all code of a module. None when that was stopped.
    pub fn read(
        memory: &dyn Memory,
        module: &Module,
        regions: &[Region],
        is_64: bool,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<ModuleCode> {
        let inside = module.base..module.base + module.size;
        // Regions that touch are one stretch of code.
        let mut code: Vec<(u64, u64)> = Vec::new();
        for r in regions.iter().filter(|r| r.executable && inside.contains(&r.base)) {
            match code.last_mut() {
                Some(last) if last.1 == r.base => last.1 += r.size,
                _ => code.push((r.base, r.base + r.size)),
            }
        }
        let stretches: Vec<(u64, u64, u64)> = code
            .iter()
            .flat_map(|&(from, to)| (from..to).step_by(PIECE as usize).map(move |at| (from, at, to)))
            .collect();
        let modules = std::slice::from_ref(module);
        let mut refs: Vec<(u32, u32)> = stretches
            .par_iter()
            .flat_map_iter(|&(from, at, to)| {
                let mut found = Vec::new();
                if cancelled() {
                    return found;
                }
                let start = at.saturating_sub(BEFORE).max(from);
                let end = (at + PIECE + 16).min(to);
                let mut bytes = vec![0; (end - start) as usize];
                memory.read_parts(start, &mut bytes);
                // Where the program's tables say that a function starts, one is in step for certain.
                let starts = if is_64 { pieces(memory, modules, start, end) } else { Vec::new() };
                let mut starts = starts.iter().map(|p| p.start).filter(|s| *s > start).peekable();
                let mut decoder = decoder(&bytes, start, is_64);
                let mut i = Instruction::default();
                while decoder.can_decode() {
                    let position = decoder.position();
                    let ip = start + position as u64;
                    if ip >= at + PIECE {
                        break;
                    }
                    decoder.decode_out(&mut i);
                    let mut next = ip + if i.is_invalid() { 1 } else { i.len() as u64 };
                    while starts.next_if(|s| *s <= ip).is_some() {}
                    let cut = starts.peek().copied().filter(|s| *s < next);
                    next = cut.unwrap_or(next);
                    if next != ip + i.len() as u64 {
                        let _ = decoder.set_position((next - start) as usize);
                        decoder.set_ip(next);
                    }
                    // What runs over the start of a function was read out of step.
                    if ip >= at && cut.is_none() && !i.is_invalid() {
                        for to in used(&i).into_iter().flatten().filter(|to| inside.contains(to)) {
                            found.push(((to - module.base) as u32, (ip - module.base) as u32));
                        }
                    }
                }
                found
            })
            .collect();
        if cancelled() {
            return None;
        }
        refs.par_sort_unstable();
        refs.dedup();
        let is_code = |at: u64| code.iter().any(|c| (c.0..c.1).contains(&at));
        let mut targets: Vec<u32> = refs.iter().map(|r| r.0).collect();
        targets.dedup();
        let texts = targets
            .par_iter()
            .filter(|to| !is_code(module.base + **to as u64))
            .filter_map(|to| Some((*to, text_at(memory, module.base + *to as u64)?)))
            .collect();
        Some(ModuleCode { module: module.clone(), is_64, refs, texts })
    }

    /// The instructions that used a place when the code was read.
    fn users(&self, to: u64) -> impl Iterator<Item = u64> {
        let to = to.checked_sub(self.module.base).and_then(|to| u32::try_from(to).ok());
        let from = to.map_or(self.refs.len(), |to| self.refs.partition_point(|r| r.0 < to));
        let same = self.refs[from..].iter().take_while(move |r| Some(r.0) == to);
        same.map(|r| self.module.base + r.1 as u64)
    }

    /// As `users`, those that still do: a script may have changed the code since.
    pub fn references(&self, memory: &dyn Memory, to: u64) -> Vec<u64> {
        let still = |at: &u64| {
            let mut bytes = [0; 15];
            memory.read_parts(*at, &mut bytes);
            let i = decoder(&bytes, *at, self.is_64).decode();
            !i.is_invalid() && used(&i).contains(&Some(to))
        };
        self.users(to).filter(still).collect()
    }

    /// The texts that the code uses and that have `part` in them, whatever its capitals, each with where it is.
    pub fn texts_with<'a>(&'a self, part: &str) -> impl Iterator<Item = (u64, &'a str)> {
        let part = part.to_lowercase();
        let fits = move |t: &&(u32, Box<str>)| t.1.to_lowercase().contains(&part);
        self.texts.iter().filter(fits).map(|t| (self.module.base + t.0 as u64, &*t.1))
    }

    /// Fixed places of the module that the code uses and that hold a pointer to data: the usual starting points
    /// to a game's objects. The original calls this Find static addresses. Each with how often it is used.
    pub fn static_pointers(&self, memory: &dyn Memory, regions: &[Region]) -> Vec<(u64, usize)> {
        let region = |at: u64| regions.iter().find(|r| (r.base..r.base + r.size).contains(&at));
        let size = if self.is_64 { 8 } else { 4 };
        let mut out = Vec::new();
        for same in self.refs.chunk_by(|a, b| a.0 == b.0) {
            let at = self.module.base + same[0].0 as u64;
            if !at.is_multiple_of(size) || !region(at).is_some_and(|r| r.writable && !r.executable) {
                continue;
            }
            let mut bytes = [0; 8];
            if !memory.read(at, &mut bytes[..size as usize]) {
                continue;
            }
            let value = u64::from_le_bytes(bytes);
            if value.is_multiple_of(size) && region(value).is_some_and(|r| r.writable && !r.executable) {
                out.push((at, same.len()));
            }
        }
        out
    }
}

/// A text that ends in a zero, in one byte or two for each letter.
fn text_at(memory: &dyn Memory, at: u64) -> Option<Box<str>> {
    let mut bytes = [0; 2 * LONGEST];
    let failed = memory.read_parts(at, &mut bytes);
    let bytes = &bytes[..failed.first().map_or(bytes.len(), |f| f.start)];
    let is_letter = |c: char| !c.is_control() || matches!(c, '\n' | '\r' | '\t');
    let is_text = |text: &str| text.chars().count() >= SHORTEST && text.chars().all(is_letter);
    let narrow = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len()).min(LONGEST)];
    // One that was cut off may end in half a letter.
    let narrow = match std::str::from_utf8(narrow) {
        Err(e) if narrow.len() == LONGEST && e.error_len().is_none() => std::str::from_utf8(&narrow[..e.valid_up_to()]),
        other => other,
    };
    if let Ok(text) = narrow
        && is_text(text)
    {
        return Some(text.into());
    }
    let wide: Vec<u16> =
        bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|c| *c != 0).collect();
    // Past the alphabets, two bytes of anything look like some sign.
    if wide.iter().any(|c| *c >= 0x2500) {
        return None;
    }
    let text = String::from_utf16(&wide).ok()?;
    is_text(&text).then(|| text.into())
}

type Slot = Arc<OnceLock<Option<Arc<ModuleCode>>>>;

/// The modules of a game that have been read, each once.
#[derive(Default)]
pub struct Library {
    modules: Mutex<HashMap<(u64, u64, String), Slot>>,
    stopped: AtomicBool,
}

impl Library {
    /// The game is gone, so nothing more is to be read.
    pub fn stop(&self) {
        self.stopped.store(true, Relaxed);
    }

    /// Reads the module when this is the first time, or waits for whoever does. None once stopped.
    pub fn read(
        &self,
        memory: &dyn Memory,
        module: &Module,
        regions: &[Region],
        is_64: bool,
    ) -> Option<Arc<ModuleCode>> {
        let key = (module.base, module.size, module.path.clone());
        let slot = self.modules.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_default().clone();
        let stopped = || self.stopped.load(Relaxed);
        slot.get_or_init(|| ModuleCode::read(memory, module, regions, is_64, &stopped).map(Arc::new)).clone()
    }

    /// As `code::references`, from what was read where that will do.
    pub fn references(
        &self,
        memory: &dyn Memory,
        modules: &[Module],
        regions: &[Region],
        is_64: bool,
        wanted: u64,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Vec<u64> {
        let range = wanted..wanted.saturating_add(1);
        let read = module_at(wanted, modules).and_then(|m| self.read(memory, m, regions, is_64));
        let (mut found, searched): (Vec<u64>, Vec<Region>) = match read {
            Some(code) => {
                let outside = |r: &&Region| module_at(r.base, modules).is_none();
                (code.references(memory, wanted), regions.iter().filter(outside).copied().collect())
            }
            None => (Vec::new(), regions.to_vec()),
        };
        found.extend(references_into(memory, &searched, is_64, range, cancelled).into_iter().map(|f| f.0));
        found.sort_unstable();
        found
    }
}
