//! Asks the user before the Lua of a cheat may change the game or the table.
//!
//! Tables come from strangers, so:
//! - The question shows all code that will run: the blocks of both sections, and the table's script and the blocks of
//!   other cheats when they call functions of those. What cannot be seen beforehand is caught on its way in
//!   (`table_script.rs`, the hook): all is put back, and the question comes again with that code too.
//! - A yes is for exactly this code. It is worked out again right before it runs.
//! - Nothing that a table holds gets at the setting or at what was allowed before.
//!
//! The table's own script is asked about as a whole before it runs at all, as tables expect, whatever it does.
//!
//! Turning a cheat off never asks, whatever its Lua does: it would stay on because of a question.
//!
//! Blocks that only read run without a question. One that turns out to write is stopped before it does, is asked
//! about, and starts over.

use crate::Session;
use crate::lua::block::words;
use crate::lua::code::SharedRunning;
use crate::lua::table_script::{State, TABLE_CHUNK};
use crate::lua::timers::TABLE_MAIN;
use crate::lua::write::{Note, Shared, WRITERS};
use crate::script::{Attempt, Turn};
use mlua::{Table, Value};
use scry_core::script::{Block, Mistake};
use scry_table::NodeId;
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::sync::Arc;

/// When to ask. It belongs to the user's settings, never to a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LuaRule {
    Always,
    /// Only for code that was not allowed before.
    New,
    #[default]
    Ask,
    Never,
}

impl LuaRule {
    pub const ALL: [LuaRule; 4] = [LuaRule::Always, LuaRule::New, LuaRule::Ask, LuaRule::Never];

    /// Used in the settings file: do not change.
    pub fn id(self) -> &'static str {
        match self {
            LuaRule::Always => "always",
            LuaRule::New => "new",
            LuaRule::Ask => "ask",
            LuaRule::Never => "never",
        }
    }

    /// Asks when the text is something else.
    pub fn of(id: &str) -> Self {
        Self::ALL.into_iter().find(|rule| rule.id() == id).unwrap_or_default()
    }
}

/// What was allowed, and what is needed to ask.
#[derive(Default)]
pub struct Consent {
    pub rule: LuaRule,
    /// Fingerprints of the code that was allowed before, for `LuaRule::New`.
    pub seen: BTreeSet<String>,
    asked: u64,
    pub(crate) notes: Shared<Note>,
    /// What scripts made in this game with `allocateMemory`.
    pub(crate) memory: Shared<u64>,
    /// Functions of the game that had not returned in time.
    pub(crate) running: SharedRunning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartKind {
    On,
    Off,
    /// The table's own script.
    Table,
    /// A block of another cheat, or of an earlier version of this one.
    Other,
}

/// Some of the code that will run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// Whose it is, for `PartKind::Other`. May be empty, or say anything: it is from the table.
    pub name: String,
    pub code: Arc<str>,
}

/// The code that the user said yes to, block by block.
pub(crate) type Allowed = Arc<HashSet<Arc<str>>>;

#[derive(Clone)]
pub(crate) enum Leave {
    /// Only to read.
    None,
    Any,
    For(Allowed),
}

/// What a script needs the user's yes for.
pub(crate) struct Asked {
    pub parts: Vec<Part>,
    pub code: Allowed,
    pub writes: Vec<&'static str>,
    /// Chunks that only turned out to be needed while it ran.
    pub extra: Vec<String>,
}

pub struct Question {
    /// For the answer: a late one is not taken for that to the next question.
    pub id: u64,
    pub entry: Option<NodeId>,
    /// What the cheat is called. It is from the table.
    pub name: String,
    /// The cheat is on already, and one of its timers got to code that was not shown.
    pub is_timer: bool,
    pub parts: Vec<Part>,
    /// What in it changes the game or the table.
    pub writes: Vec<&'static str>,
    code: Allowed,
}

/// Tells code apart from any other, also from one made to look the same. None if Windows cannot say.
fn fingerprint(parts: &[Part]) -> Option<String> {
    let mut each: Vec<_> = parts.iter().map(|p| (p.kind, &p.code)).collect();
    each.sort();
    // What a yes allows has grown to code in the game and to timers: one from before does not count for that.
    let mut bytes = b"entries, code and timers".to_vec();
    for (kind, code) in each {
        bytes.push(kind as u8);
        bytes.extend((code.len() as u64).to_le_bytes());
        bytes.extend(code.as_bytes());
    }
    Some(sha256(&bytes)?.iter().map(|b| format!("{b:02x}")).collect())
}

fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptHash(
            algorithm: isize,
            secret: *const u8,
            secret_len: u32,
            input: *const u8,
            input_len: u32,
            output: *mut u8,
            output_len: u32,
        ) -> i32;
    }
    const SHA256: isize = 0x41;
    let mut out = [0; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    let status = unsafe { BCryptHash(SHA256, std::ptr::null(), 0, bytes.as_ptr(), len, out.as_mut_ptr(), 32) };
    (status == 0).then_some(out)
}

/// A block without the empty lines that give it its line numbers.
pub(crate) fn code_of(block: &Block) -> &str {
    block.code.trim_start_matches('\n').trim_end()
}

/// The Lua of one section.
pub(crate) fn part_of(kind: PartKind, blocks: &[Block]) -> Option<Part> {
    let code = blocks.iter().map(code_of).collect::<Vec<_>>().join("\n\n").into();
    (!blocks.is_empty()).then(|| Part { kind, name: String::new(), code })
}

/// The functions of ours that these words name, unless the table has its own by that name.
pub(crate) fn writers(state: &State, code: &str) -> Vec<&'static str> {
    let named: HashSet<&str> = words(code).into_iter().map(|w| w.name).collect();
    let is_ours = |name: &&str| match state.lua.globals().raw_get::<Value>(*name) {
        // Some of ours are in Lua.
        Ok(Value::Function(f)) => f.info().what == "C" || f.info().source.as_deref() == Some("=scry"),
        _ => false,
    };
    WRITERS.into_iter().filter(|name| named.contains(name)).filter(is_ours).collect()
}

/// The chunks of a script by the name that Lua has for them, and all code that it may run.
pub(crate) struct Reach {
    pub chunks: HashSet<String>,
    pub parts: Vec<Part>,
    pub code: HashSet<Arc<str>>,
}

/// Follows the names in the code to the functions they stand for now, and so on from there.
pub(crate) fn reach(state: &State, own: Vec<Part>, blocks: &[(String, &Block)], extra: &[String]) -> Reach {
    let globals = state.lua.globals();
    let chunks = blocks.iter().map(|b| b.0.clone()).collect();
    let code = blocks.iter().map(|b| code_of(b.1).into()).collect();
    let mut out = Reach { chunks, parts: own, code };
    let mut walk = Walk { known: HashSet::new(), found: VecDeque::new(), left: 200_000 };
    // Additions to Lua's own are called without their name: `text:trim()`.
    for name in ["string", "table", "math", "coroutine", "utf8"] {
        walk.value(&globals.raw_get(name).unwrap_or(Value::Nil));
    }
    walk.meta(globals.metatable());
    walk.meta(state.lua.type_metatable::<mlua::LuaString>());
    walk.found.extend(extra.iter().cloned());

    let mut codes: VecDeque<Arc<str>> = out.parts.iter().map(|p| p.code.clone()).collect();
    // What the script makes itself is its own by the time it is called.
    let mut own_names: HashSet<String> = HashSet::new();
    for code in &codes {
        own_names.extend(words(code).into_iter().filter(|w| w.is_new).map(|w| w.name.to_string()));
    }
    let mut looked_up = HashSet::new();
    loop {
        while let Some(chunk) = walk.found.pop_front() {
            if out.chunks.contains(&chunk) {
                continue;
            }
            let Some((name, code)) = state.world(|w| w.chunks.get(&chunk).cloned()).flatten() else { continue };
            let kind = if chunk == TABLE_CHUNK { PartKind::Table } else { PartKind::Other };
            out.chunks.insert(chunk);
            codes.push_back(code.clone());
            // The same as a block of its own, from the last time or from a check.
            if out.code.insert(code.clone()) {
                out.parts.push(Part { kind, name, code });
            }
        }
        let Some(code) = codes.pop_front() else { return out };
        for word in words(&code) {
            if !own_names.contains(word.name) && looked_up.insert(word.name.to_string()) {
                walk.value(&globals.raw_get(word.name).unwrap_or(Value::Nil));
            }
        }
    }
}

/// Goes through values for the functions in them.
struct Walk {
    known: HashSet<usize>,
    /// The chunks that those are from.
    found: VecDeque<String>,
    /// How much more to look at. What is missed is caught once it runs.
    left: usize,
}

impl Walk {
    fn value(&mut self, value: &Value) {
        let mut todo = vec![value.clone()];
        while let Some(value) = todo.pop() {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            match &value {
                Value::Function(f) if self.known.insert(f.to_pointer() as usize) => {
                    let source = f.info().source.unwrap_or_default();
                    self.found.extend(source.strip_prefix('=').filter(|s| is_chunk(s)).map(String::from));
                }
                Value::Table(t) if self.known.insert(t.to_pointer() as usize) => {
                    todo.extend(t.metatable().map(Value::Table));
                    let _ = t.for_each::<Value, Value>(|key, value| {
                        let is_more = |v: &Value| matches!(v, Value::Function(_) | Value::Table(_));
                        todo.extend([key, value].into_iter().filter(is_more));
                        Ok(())
                    });
                }
                _ => {}
            }
        }
    }

    fn meta(&mut self, table: Option<Table>) {
        self.value(&table.map_or(Value::Nil, Value::Table));
    }
}

/// Whether Lua has this name for code of a table, not for ours.
pub(crate) fn is_chunk(name: &str) -> bool {
    name == TABLE_CHUNK || name.starts_with("block")
}

impl Session {
    /// What the user has to answer before a cheat goes on. Those after it wait.
    pub fn question(&self) -> Option<&Question> {
        // Not only of the first: one that a timer wants to have turned goes before one that waits for an answer.
        let turning = self.turns.iter().filter_map(|t| t.attempt.as_ref());
        turning.chain(self.asking_timers()).find_map(|a| a.question.as_ref())
    }

    /// How many entries wait behind the one that is asked about.
    pub fn waiting(&self) -> usize {
        self.turns.iter().map(|t| t.entries.len()).sum::<usize>().saturating_sub(1)
    }

    /// Goes by the setting, or keeps the question until it is answered.
    pub(crate) fn ask(&mut self, attempt: &mut Attempt, asked: Asked) -> Result<(), Mistake> {
        let Asked { parts, code, writes, extra } = asked;
        attempt.extra = extra;
        // The same code by another way, or as a block of another cheat.
        if matches!(&attempt.leave, Leave::For(allowed) if code.is_subset(allowed)) {
            return Ok(());
        }
        let is_seen = || fingerprint(&parts).is_some_and(|print| self.consent.seen.contains(&print));
        match self.consent.rule {
            LuaRule::Always => attempt.leave = Leave::Any,
            LuaRule::New if is_seen() => attempt.leave = Leave::For(code),
            LuaRule::Never => {
                return Err("its Lua changes the game or the table, and by your settings that never runs. \
                            \"Lua in scripts\" in the settings changes that"
                    .into());
            }
            // No AI answers for the user, nor makes a window open while they play.
            _ if attempt.entry.is_some_and(|entry| self.ai.turning.contains(&entry)) => {
                return Err("its Lua changes the game or the table, which Scry asks the user about first. Only \
                            they can turn it on, in Scry's table"
                    .into());
            }
            _ => {
                self.consent.asked += 1;
                let (id, entry, name) = (self.consent.asked, attempt.entry, attempt.name.clone());
                let is_timer = attempt.timer.is_some_and(|id| id != TABLE_MAIN);
                attempt.question = Some(Question { id, entry, name, is_timer, parts, writes, code });
            }
        }
        Ok(())
    }

    pub(crate) fn answer(&mut self, id: u64, yes: bool) -> Result<(), String> {
        if self.answer_timer(id, yes) {
            return Ok(());
        }
        let is_it = |t: &Turn| t.attempt.as_ref().and_then(|a| a.question.as_ref()).is_some_and(|q| q.id == id);
        let Some(at) = self.turns.iter().position(is_it) else { return Ok(()) };
        let Some(question) = self.turns[at].attempt.as_mut().and_then(|a| a.question.take()) else { return Ok(()) };
        if yes {
            let leave = self.said_yes(question);
            if let Some(attempt) = &mut self.turns[at].attempt {
                attempt.leave = leave;
            }
        } else {
            // The others of a turn may build on this one.
            let attempt = self.turns.remove(at).and_then(|t| t.attempt);
            if let Some(mut attempt) = attempt {
                self.give_up(&mut attempt);
            }
            self.say(format!("{} stays off", question.name), false);
        }
        self.go_on_turning()
    }

    pub(crate) fn said_yes(&mut self, question: Question) -> Leave {
        self.consent.seen.extend(fingerprint(&question.parts));
        Leave::For(question.code)
    }

    /// Says what could not be put back.
    pub(crate) fn poll_notes(&mut self) {
        let notes = std::mem::take(&mut *self.consent.notes.lock().unwrap_or_else(|e| e.into_inner()));
        for (text, is_error) in notes {
            self.say(text, is_error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_are_those_of_exactly_this_code() {
        let hex = |b: &[u8]| sha256(b).unwrap().iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let part = |kind, code: &str| Part { kind, name: String::new(), code: code.into() };
        let all = [
            vec![part(PartKind::On, "ab"), part(PartKind::Off, "c")],
            vec![part(PartKind::On, "a"), part(PartKind::Off, "bc")],
            vec![part(PartKind::On, "c"), part(PartKind::Off, "ab")],
            vec![part(PartKind::On, "ab")],
            vec![part(PartKind::On, "ab"), part(PartKind::Off, "c"), part(PartKind::Table, "")],
        ];
        let prints: BTreeSet<_> = all.iter().map(|p| fingerprint(p).unwrap()).collect();
        assert_eq!(prints.len(), all.len());
        let mut turned = all[0].clone();
        turned.reverse();
        assert_eq!(fingerprint(&turned), fingerprint(&all[0]));
    }
}
