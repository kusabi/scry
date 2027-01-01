//! Where functions start among lines of code, and what only fills the room between them.
//!
//! 64-bit programs have tables that say it, all but functions that call nothing and use no stack. Elsewhere there is
//! only a guess: what comes after code that ended and bytes that do nothing, at a multiple of 16.

use crate::Memory;
use crate::calls::{Piece, pieces};
use crate::code::{Disassembler, Line};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Mnemonic};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// By the tables of the program.
    Certain,
    Guessed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    starts: Vec<(u64, Start)>,
    /// Those with nothing before them but what compilers also put inside functions.
    doubtful: Vec<u64>,
    padding: Vec<Range<u64>>,
}

impl Marks {
    /// The last start that is not after this address.
    pub(crate) fn last_until(&self, address: u64) -> Option<u64> {
        self.starts.iter().map(|s| s.0).filter(|s| *s <= address).max()
    }

    /// Whether a function starts at this address.
    pub fn start(&self, address: u64) -> Option<Start> {
        self.starts.iter().find(|s| s.0 == address).map(|s| s.1)
    }

    /// Starts that are known from elsewhere, `(start, end)` of each: they are certain, and a guess inside one is wrong.
    pub fn known(&mut self, methods: impl IntoIterator<Item = (u64, u64)>) {
        for (start, end) in methods {
            self.starts.retain(|s| !(s.0 > start && s.0 < end) && s.0 != start);
            self.doubtful.retain(|d| !(*d > start && *d < end));
            self.starts.push((start, Start::Certain));
        }
        self.starts.sort_unstable_by_key(|s| s.0);
    }

    pub fn is_padding(&self, address: u64) -> bool {
        self.padding.iter().any(|p| p.contains(&address))
    }
}

/// How the code before a line ended.
#[derive(Clone, Copy, Default)]
struct Before {
    /// Nothing runs on from there.
    is_end: bool,
    /// Where it jumped to.
    to: Option<u64>,
}

/// Where the bytes end that do nothing, from `at` on. They stop at `limit`, where something is known to start.
fn filler(bytes: &[u8], at: u64, limit: u64, is_64: bool) -> u64 {
    let mut now = at;
    while now < limit {
        let rest = &bytes[(now - at) as usize..];
        now += match rest {
            [0xcc, ..] => 1,
            // The last of an odd number of them.
            [0, ..] if now + 1 == limit || (now + 1).is_multiple_of(16) => 1,
            [0, 0, ..] => 2,
            _ => {
                let bitness = if is_64 { 64 } else { 32 };
                let i = Decoder::with_ip(bitness, rest, now, DecoderOptions::NONE).decode();
                if i.is_invalid() || i.mnemonic() != Mnemonic::Nop {
                    break;
                }
                i.len() as u64
            }
        };
    }
    now.min(limit)
}

/// The first address from `at` on that holds more than bytes that do nothing.
pub(crate) fn after_filler(memory: &dyn Memory, at: u64, is_64: bool) -> u64 {
    let mut bytes = vec![0; 256];
    let failed = memory.read_parts(at, &mut bytes);
    bytes.truncate(failed.first().map_or(bytes.len(), |f| f.start));
    filler(&bytes, at, at + bytes.len() as u64, is_64)
}

/// Instructions that end the game, after calls that do not return.
const STOPS: [&[u8]; 2] = [&[0x0f, 0x0b], &[0xcd, 0x29]];

/// Whether a function seems to begin here: it puts registers on the stack, and then takes room there or marks the place.
fn is_prologue(bytes: &[u8]) -> bool {
    // Room for Windows to patch a jump into.
    let mut rest = bytes.strip_prefix(&[0x8b, 0xff]).unwrap_or(bytes);
    let mut pushes = 0;
    while let [0x50..=0x57, after @ ..] | [0x41, 0x50..=0x57, after @ ..] = rest {
        rest = after;
        pushes += 1;
    }
    match rest {
        // sub rsp
        [0x48, 0x81 | 0x83, 0xec, ..] => true,
        // sub esp; mov ebp, esp; mov rbp, rsp
        [0x81 | 0x83, 0xec, ..] | [0x8b, 0xec, ..] | [0x89, 0xe5, ..] => pushes > 0,
        [0x48, 0x8b, 0xec, ..] | [0x48, 0x89, 0xe5, ..] => pushes > 0,
        _ => false,
    }
}

/// Small numbers of four bytes: by how much a `switch` jumps, which compilers put after the code of a function.
fn is_table(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[2..4] == [0, 0] && bytes[6..8] == [0, 0]
}

/// `before` tells how the code above the first line ended. It is asked only when that matters, with the
/// number of bytes that do nothing.
fn walk(lines: &[Line], pieces: &[Piece], is_64: bool, before: impl FnOnce(u64) -> Before) -> (Marks, Before) {
    let mut marks = Marks::default();
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else { return Default::default() };
    let bytes: Vec<u8> = lines.iter().flat_map(|l| l.bytes.iter().copied()).collect();
    let end = last.address + last.bytes.len() as u64;
    let mut ask = Some(before);
    let mut now = Before::default();
    let mut padded_to = first.address;
    for line in lines {
        let at = line.address;
        let next = at + line.bytes.len() as u64;
        if let Some(piece) = pieces.iter().find(|p| (p.start..p.end).contains(&at)) {
            if piece.is_start && piece.start == at {
                marks.starts.push((at, Start::Certain));
            }
            // It may end in a call that does not return.
            now = Before { is_end: line.ends_flow || next >= piece.end, to: line.target.filter(|_| line.is_branch) };
            ask = None;
            continue;
        }
        if at < padded_to {
            continue;
        }
        let limit = pieces.iter().map(|p| p.start).find(|s| *s > at).unwrap_or(u64::MAX).min(end);
        let to = filler(&bytes[(at - first.address) as usize..], at, limit, is_64);
        if to > at {
            if let Some(ask) = ask.take() {
                now = ask(to - at);
            }
            // Code that comes to an int3 does not run on either.
            if now.is_end || line.bytes[0] == 0xcc {
                now.is_end = true;
                marks.padding.push(at..to);
                padded_to = to;
                // A loop may start with a jump over such bytes to its condition.
                let is_loop = now.to.is_some_and(|t| (to..to + 0x100).contains(&t));
                let rest = &bytes[(to - first.address) as usize..];
                let gap = &bytes[(at - first.address) as usize..(to - first.address) as usize];
                let is_wide = gap.len() > 2 && gap.iter().all(|b| *b == 0xcc);
                let is_sure = is_wide || is_prologue(rest);
                if (is_sure || to.is_multiple_of(16) && !is_loop && !is_table(rest)) && to < limit {
                    marks.starts.push((to, Start::Guessed));
                    if !is_sure {
                        marks.doubtful.push(to);
                    }
                }
                continue;
            }
        } else if now.is_end && is_prologue(&bytes[(at - first.address) as usize..]) {
            marks.starts.push((at, Start::Guessed));
        }
        ask = None;
        now = Before {
            is_end: line.ends_flow || STOPS.contains(&&line.bytes[..]),
            to: line.target.filter(|_| line.is_branch),
        };
    }
    (marks, now)
}

/// How far around a place its function is looked at.
const NEAR: u64 = 0x400;

/// Whether code above goes on past this place or right at it, or code below goes back over it. Jumps with a condition,
/// and short ones, stay within their function, so the place is inside one. Nothing is read below `floor`.
pub(crate) fn is_inside(memory: &dyn Memory, at: u64, floor: u64, is_64: bool) -> bool {
    let crosses = |from: u64, to: u64, is_over: &dyn Fn(u64) -> bool| {
        let mut bytes = vec![0; (to - from) as usize];
        let failed = memory.read_parts(from, &mut bytes);
        // Only what is of one piece with the place itself.
        let (skip, end) = match from < at {
            true => (failed.last().map_or(0, |f| f.end), bytes.len()),
            false => (0, failed.first().map_or(bytes.len(), |f| f.start)),
        };
        let start = from + skip as u64;
        let bitness = if is_64 { 64 } else { 32 };
        let mut all = Decoder::with_ip(bitness, &bytes[skip.min(end)..end], start, DecoderOptions::NONE).into_iter();
        all.any(|i| {
            let stays = match i.flow_control() {
                FlowControl::ConditionalBranch => true,
                FlowControl::UnconditionalBranch => i.len() == 2,
                _ => false,
            };
            stays && !i.is_invalid() && is_over(i.near_branch_target())
        })
    };
    crosses(at.saturating_sub(NEAR).max(floor).min(at), at, &|to| to >= at)
        || crosses(at, at.saturating_add(NEAR), &|to| to < at)
}

impl Disassembler {
    /// `count` lines of code with where functions start. A line starts at `through`, if it comes that far, and at
    /// every start of a function: above it the code can be read out of step.
    pub fn page(&mut self, memory: &dyn Memory, address: u64, through: u64, count: usize) -> (Vec<Line>, Marks) {
        let reach = address.saturating_add(count as u64 * 15);
        let is_64 = self.is_64;
        let modules = self.modules.clone();
        let known = |from| if is_64 { pieces(memory, &modules, from, reach) } else { Vec::new() };
        let all = known(address);
        let mut cuts: Vec<u64> = all.iter().filter(|p| p.is_start).map(|p| p.start).chain([through]).collect();
        loop {
            cuts.retain(|c| *c > address && *c < reach);
            cuts.sort_unstable();
            cuts.dedup();
            let lines = self.lines_cut(memory, address, &cuts, count);
            let (mut marks, _) = walk(&lines, &all, is_64, |_| {
                let from = self.back(memory, address, 20);
                let above = self.lines_cut(memory, from, &[address], (address - from) as usize);
                let above: Vec<Line> = above.into_iter().take_while(|l| l.address < address).collect();
                // Nobody writes so many of them into a function.
                walk(&above, &known(from), is_64, |len| Before { is_end: len >= 16, to: None }).1
            });
            marks.starts.retain(|&(at, _)| {
                let floor = || known(at.saturating_sub(NEAR)).iter().map(|p| p.end).filter(|e| *e <= at).max();
                !marks.doubtful.contains(&at) || !is_inside(memory, at, floor().unwrap_or(0), is_64)
            });
            let is_line = |at: u64| lines.binary_search_by_key(&at, |l| l.address).is_ok();
            let hidden: Vec<u64> = marks.starts.iter().map(|s| s.0).filter(|s| !is_line(*s)).collect();
            if hidden.iter().all(|h| cuts.contains(h)) {
                return (lines, marks);
            }
            cuts.extend(hidden);
        }
    }

    /// The lines of [`Disassembler::page`].
    pub fn lines_through(&mut self, memory: &dyn Memory, address: u64, through: u64, count: usize) -> Vec<Line> {
        self.page(memory, address, through, count).0
    }
}
