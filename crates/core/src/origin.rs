//! Which function a line of code belongs to: where that starts.
//!
//! Where the program's tables do not say it (32-bit programs, small functions, code made at run time) it is a guess,
//! from the same marks that the lines get (`starts`) and from what other code calls.

use crate::Memory;
use crate::address::describe;
use crate::calls::{known_start, pieces};
use crate::code::{Disassembler, Line, references_into};
use crate::metadata::CompiledCode;
use crate::process::{Module, Region};
use crate::starts::{after_filler, is_inside};
use iced_x86::{Decoder, DecoderOptions, FlowControl};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A function that starts further above a line is not found. Longer ones are rare.
const REACH: u64 = 0x10000;
/// So much is read at a time on the way up.
const STEP: u64 = 0x400;

/// What a start follows from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The program's own tables: certain.
    Tables,
    /// Bytes that do nothing lie before it, after code that ended.
    Gap,
    /// So many places call it.
    Called(usize),
    /// Both of these.
    Both(usize),
    /// Nothing but that the code before it belongs to another function, or that there is none.
    First,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub start: u64,
    pub why: Why,
}

/// The game, as far as it is needed here.
pub struct Code<'a> {
    pub memory: &'a dyn Memory,
    pub modules: &'a Arc<Vec<Module>>,
    pub regions: &'a [Region],
    /// Methods the game compiled: they know where they start.
    pub compiled: Option<&'a CompiledCode>,
    pub is_64: bool,
}

impl Code<'_> {
    fn disassembler(&self) -> Disassembler {
        Disassembler::new(self.is_64, self.modules.clone())
    }

    /// Where the function around a line starts, if the compiled methods or the program's tables say so.
    pub fn certain(&self, at: u64) -> Option<u64> {
        known_start(self.memory, self.modules, self.compiled, self.is_64, at)
    }

    fn is_code(&self, at: u64) -> bool {
        self.regions.iter().any(|r| r.executable && at >= r.base && at - r.base < r.size)
    }

    /// Nothing before this belongs to the function around `at`, and whether that is because something else ends there.
    fn floor(&self, at: u64) -> (u64, bool) {
        let mut base = at;
        while let Some(r) = self.regions.iter().find(|r| r.executable && (r.base..=r.base + r.size).contains(&base))
            && r.base < base
        {
            base = r.base;
        }
        let far = at.saturating_sub(REACH);
        let before = if self.is_64 { pieces(self.memory, self.modules, far.max(base), at) } else { Vec::new() };
        let known = before.iter().map(|p| p.end).filter(|e| *e <= at).max();
        let base = known.map_or(base, |end| end.max(base));
        if base < far { (far, false) } else { (base, true) }
    }

    /// The last start above a line that Memory marks as well.
    fn marked(&self, at: u64, floor: u64, cancelled: &dyn Fn() -> bool) -> Option<u64> {
        let mut d = self.disassembler();
        let mut end = at;
        while !cancelled() {
            let from = match end - floor {
                ..=STEP => floor,
                _ => d.back(self.memory, end - STEP, 1).max(floor),
            };
            let (_, marks) = d.page(self.memory, from, end, (end - from) as usize + 1);
            if let Some(start) = marks.last_until(end).filter(|s| *s >= floor) {
                return Some(start);
            }
            if from <= floor {
                return None;
            }
            end = from;
        }
        None
    }

    /// The lines from one place up to another, if one starts right there.
    fn between(&self, from: u64, to: u64) -> Vec<Line> {
        let mut lines = Vec::new();
        let (mut d, mut at) = (self.disassembler(), from);
        while at < to {
            let more = d.lines(self.memory, at, 200);
            let Some(last) = more.last() else { break };
            at = last.address + last.bytes.len() as u64;
            lines.extend(more);
        }
        lines.retain(|l| l.address < to);
        lines
    }

    /// Whether the code before a place ends there, so that something new may start.
    fn is_open(&self, from: u64, at: u64, calls: usize) -> bool {
        // Read on from a known start it is in step. Else it was read long enough to be.
        let from = from.max(at.saturating_sub(STEP));
        let lines = self.between(from, at);
        let Some(last) = lines.last() else { return true };
        // A call may be the last thing too, when it does not return.
        let is_call = last.is_branch && !last.ends_flow && last.bytes[0] == 0xe8;
        let is_filler = after_filler(self.memory, last.address, self.is_64) == at;
        last.address + last.bytes.len() as u64 == at && (last.ends_flow || is_filler || is_call && calls > 1)
    }

    /// Places that code calls, with how often.
    fn called(&self, from: u64, to: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> BTreeMap<u64, usize> {
        let mut out = BTreeMap::new();
        for (at, to) in references_into(self.memory, self.regions, self.is_64, from..to + 1, cancelled) {
            let mut bytes = [0; 15];
            self.memory.read_parts(at, &mut bytes);
            let i = Decoder::with_ip(if self.is_64 { 64 } else { 32 }, &bytes, at, DecoderOptions::NONE).decode();
            if i.flow_control() == FlowControl::Call {
                *out.entry(to).or_default() += 1;
            }
        }
        out
    }

    /// Where the function around a line starts, without what other code calls: quick, but knows less.
    pub fn near(&self, at: u64, cancelled: &dyn Fn() -> bool) -> Option<Origin> {
        if let Some(start) = self.certain(at) {
            return Some(Origin { start, why: Why::Tables });
        }
        if !self.is_code(at) || self.is_filler(at) {
            return None;
        }
        let (floor, is_end) = self.floor(at);
        if let Some(start) = self.marked(at, floor, cancelled) {
            return Some(Origin { start, why: Why::Gap });
        }
        // The first code after what belongs to something else.
        let first = after_filler(self.memory, floor, self.is_64);
        (is_end && first <= at).then_some(Origin { start: first, why: Why::First })
    }

    /// Where the function around a line starts. Goes through all code of the game, unless the tables know.
    pub fn origin(&self, at: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Origin> {
        let near = self.near(at, cancelled);
        if near.is_some_and(|n| n.why == Why::Tables) || !self.is_code(at) || self.is_filler(at) {
            return near;
        }
        let floor = self.floor(at).0;
        let from = near.map_or(floor, |n| n.start);
        let called = self.called(from, at, cancelled);
        for (&to, &count) in called.iter().rev() {
            if near.is_some_and(|n| n.start == to) {
                return Some(Origin { start: to, why: Why::Both(count) });
            }
            if self.is_open(from, to, count) && !is_inside(self.memory, to, floor, self.is_64) {
                return Some(Origin { start: to, why: Why::Called(count) });
            }
        }
        near
    }

    /// Why a function cannot start at an address that somebody chose for the one around `line`, or else what makes that
    /// unlikely. `guess` is where it seemed to start.
    pub fn check(&self, start: u64, line: u64, guess: Option<u64>) -> Result<Option<String>, String> {
        let name = |at| describe(at, self.modules).replace('"', "");
        if !self.is_code(start) {
            return Err("There is no code at this address.".into());
        }
        if let Some(other) = self.certain(start).filter(|other| *other != start) {
            return Err(format!("This is inside the function that starts at {}.", name(other)));
        }
        let mut d = self.disassembler();
        if d.lines(self.memory, start, 1).first().is_none_or(|l| l.text().starts_with("db ")) {
            return Err("The bytes at this address are not an instruction.".into());
        }
        if guess == Some(start) {
            return Ok(None);
        }
        if start > line {
            return Ok(Some("This comes after the line you clicked.".into()));
        }
        if self.certain(start).is_some() && self.certain(line) != Some(start) {
            return Ok(Some("The function that starts here ends before the line you clicked.".into()));
        }
        if self.is_filler(start) {
            return Ok(Some("Here are only bytes that fill the room between two functions.".into()));
        }
        let from = d.back(self.memory, start.saturating_sub(STEP), 1).max(self.floor(start).0);
        let above = self.between(from, start);
        if above.last().is_some_and(|l| l.address + l.bytes.len() as u64 != start) {
            return Ok(Some("Read from further above, this is in the middle of an instruction.".into()));
        }
        // Whoever chose it may know that the call before it does not return.
        if !self.is_open(from, start, 2) {
            return Ok(Some("The code above goes on into this line, so it is probably inside a function.".into()));
        }
        let between = guess.filter(|guess| *guess > start);
        Ok(between
            .map(|guess| format!("Another function seems to start between here and your line, at {}.", name(guess))))
    }

    /// Whether a line only fills the room between two functions.
    pub fn is_filler(&self, at: u64) -> bool {
        let mut d = self.disassembler();
        let from = d.back(self.memory, at, 8);
        d.page(self.memory, from, at, 12).1.is_padding(at)
    }
}
