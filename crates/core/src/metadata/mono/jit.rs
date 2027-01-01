//! Which methods Mono has compiled so far, from its own table of them (`jit_code_hash` in a domain): a hash of
//! method to what the compiler made of it. In Mono's sources (`mini/mini-runtime.c`, `metadata/domain-internals.h`):
//!
//! - the table is three functions, two numbers (lines and entries), and where the lines are;
//! - what it holds begins with the method, then the next one of its line, where its code starts, how its stack is
//!   undone (4 bytes) and how long it is;
//! - a method is two flags of 2 bytes, its number, then its class.

use super::Words;
use crate::metadata::getter::Getter;
use crate::process::Module;

/// More lines or entries than a game has are a mistake.
const MOST_LINES: u64 = 1 << 22;
const MOST_ENTRIES: usize = 1 << 21;
/// A longer function is a mistake.
const MOST_CODE: u64 = 1 << 24;
const METHOD_DEF: u32 = 0x06;

/// Where the table is in a domain.
#[derive(Clone, Copy, Debug)]
pub struct Table {
    at: u64,
}

pub struct Entry {
    /// The class of the method, and its number in the file.
    pub class: u64,
    pub token: u32,
    pub start: u64,
    pub size: u64,
}

impl Table {
    pub fn find(w: Words, domain: u64, module: &Module) -> Option<Table> {
        let block = w.block(domain, super::DOMAIN);
        let is_code = |at: u64| at >= module.base && at - module.base < module.size;
        let numbers = 8 / w.word;
        (0..block.len() - 3 - numbers).find_map(|i| {
            if !block[i..i + 3].iter().all(|at| is_code(*at)) {
                return None;
            }
            // The last of the three says where the next one is.
            let next = Getter::new(w.memory, block[i + 2], w.word == 8)?.distance()?;
            let table = Table { at: (i * w.word) as u64 };
            let (lines, _, at) = table.state(w, domain)?;
            if next != w.word as u64 {
                return None;
            }
            // What is in it has to be compiled methods.
            let some = w.block(at, lines.min(512) as usize * w.word);
            let first = some.into_iter().filter(|entry| *entry != 0).take(8);
            first.map(|entry| Self::entry(w, entry)).all(|e| e.is_some()).then_some(table)
        })
    }

    /// How many lines and entries there are, and where the lines are. Changes when something is compiled.
    pub fn state(&self, w: Words, domain: u64) -> Option<(u64, u64, u64)> {
        let at = w.after(domain + self.at, 3);
        let lines = w.number(at, 4).filter(|lines| (1..=MOST_LINES).contains(lines))?;
        Some((lines, w.number(at + 4, 4)?, w.pointer(at + 8)?))
    }

    /// None when this is not a compiled method of a file: wrappers that Mono writes itself have no number.
    fn entry(w: Words, at: u64) -> Option<Entry> {
        let method = w.pointer(at)?;
        let token = w.number(method + 4, 4)? as u32;
        if !matches!(token >> 24, 0 | METHOD_DEF) {
            return None;
        }
        let class = w.pointer(method + 8)?;
        let start = w.number(w.after(at, 2), w.word)?;
        let size = w.number(w.after(at, 3) + 4, 4)?;
        ((1..MOST_CODE).contains(&size) && start >= 0x10000).then_some(Entry { class, token, start, size })
    }

    /// Those that are methods of a file.
    pub fn entries(&self, w: Words, domain: u64) -> Vec<Entry> {
        let Some((lines, _, at)) = self.state(w, domain) else { return Vec::new() };
        let (mut out, mut seen) = (Vec::new(), 0);
        for mut entry in w.block(at, lines as usize * w.word) {
            while entry != 0 && w.is_pointer(entry) && seen < MOST_ENTRIES {
                seen += 1;
                out.extend(Self::entry(w, entry).filter(|e| e.token >> 24 == METHOD_DEF));
                entry = w.pointer(w.after(entry, 1)).unwrap_or(0);
            }
        }
        out
    }
}
