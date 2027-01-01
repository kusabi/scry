//! `{$lua}` blocks in scripts: they look at the game and return text for the script.
//!
//! They share Lua with the table's own script, which runs here too. Those of its functions that write (`lua/write.rs`) need the
//! user's yes first (`lua/consent.rs`). What is missing is refused by name, also when the block catches the error, and
//! puts back what was written by then. What a block names or comments counts only once its script is on or off.
//!
//! They run on a thread of their own, so the window goes on, and end after [`LIMIT`] or when cancelled.

use crate::lua::code::Assembled;
use crate::lua::consent::{Asked, Leave, Part, PartKind, code_of, part_of, reach, writers};
use crate::lua::records::{Record, changes_in, surely_changes};
use crate::lua::table_script::{State, TABLE_CHUNK, World, block_of, lacks, neither, plain};
use crate::lua::timers::{self, TABLE_LIMIT, TABLE_MAIN, run_timer};
use crate::lua::turns::{Changes, Desk, FromLua, Task, ToLua};
use crate::lua::write::{Halt, Journal, Pretend, WRITERS};
use crate::{Running, Session};
use mlua::{Function, Lua, Value};
use scry_core::scan::Progress;
use scry_core::script::{Block, Mistake, Section, read};
use scry_table::NodeId;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);
/// How long they may sleep and wait for the game. The user can cancel it.
const MOST_WAIT: Duration = Duration::from_secs(300);
/// How much text one block may return.
const MOST_TEXT: usize = 1 << 20;

/// What a block did besides returning text.
#[derive(Clone, Default)]
pub(crate) struct Work {
    /// Names in lower case, None for those it took back.
    pub names: HashMap<String, Option<u64>>,
    /// Address, whether it is a header, and the text.
    pub remarks: Vec<(u64, bool, String)>,
    pub said: Vec<String>,
    /// The first thing it asked for that it cannot have.
    pub denied: Option<String>,
    pub is_check: bool,
    /// It is the table's own script: what it names counts at once, and what is missing only fails the call.
    pub is_table: bool,
    pub pretend: Pretend,
}

/// The blocks of one section of a script.
pub(crate) struct Job {
    /// What they get as `memrec`.
    pub entry: Option<NodeId>,
    /// What the script is called, for when others use its functions.
    pub name: String,
    pub section: Section,
    pub blocks: Vec<Block>,
    /// Those of `[DISABLE]`, when this is `[ENABLE]`. Looked at only: what cannot be turned off should not be
    /// turned on.
    pub later: Vec<Block>,
    /// From an earlier part of the same check.
    pub work: Work,
    pub leave: Leave,
    /// See [`Asked::extra`].
    pub extra: Vec<String>,
    /// See `On::number`.
    pub number: u64,
    /// What `autoAssemble` did for this cheat until now.
    pub assembled: Assembled,
    /// Runs this timer instead of the blocks. The text is that of its script.
    pub timer: Option<(u64, Arc<str>)>,
}

pub(crate) enum Ended {
    /// What each block returned, and what they did.
    Done {
        texts: Vec<String>,
        work: Box<Work>,
        journal: Option<Journal>,
        leave: Leave,
        changes: Box<Changes>,
        /// What went wrong in a timer. The rest of it counts all the same.
        problem: Option<String>,
    },
    /// The game is as it was, and the user is to be asked.
    Asks(Asked),
}

pub(crate) type Done = Result<Ended, Mistake>;

/// Blocks that run, or wait until another entry is on or off.
pub(crate) struct Blocks {
    pub from: Running<FromLua>,
    pub to: Sender<ToLua>,
    /// It asked for another entry to be turned, and waits.
    pub is_waiting: bool,
}

impl Session {
    /// None while other blocks still run.
    pub(crate) fn run_blocks(&mut self, job: Job) -> Result<Option<Blocks>, Mistake> {
        let is_home = self.lua_is_home();
        let host = self.turns.front().and_then(|t| t.attempt.as_ref()?.blocks.as_ref()).filter(|b| b.is_waiting);
        let host = host.filter(|_| !job.work.is_check).map(|b| b.to.clone());
        if !is_home && host.is_none() {
            return Ok(None);
        }
        let (send, result) = channel();
        let (to, answers) = channel();
        let progress = Arc::new(Progress::default());
        // The table's own script starts before there is a game.
        let process = if job.work.is_table { self.process.clone() } else { Some(self.process()?) };
        let notes = self.consent.notes.clone();
        let from = Running { result, progress: progress.clone() };
        let mut task = Task { job, progress, process, notes, desk: Desk { send, answers }, seen: None };
        if is_home {
            let (go_home, home) = channel();
            let state = self.lend_lua(home)?;
            // Calls inside calls need more room than a thread usually has.
            let thread = std::thread::Builder::new().stack_size(16 << 20);
            let work = move || {
                let (done, desk) = run(&state, task);
                // In this order: whoever has the result finds Lua at home.
                let _ = go_home.send(state);
                let _ = desk.map(|desk| desk.send.send(FromLua::Done(Box::new(done))));
            };
            thread.spawn(work).map_err(|e| format!("Lua cannot run: {e}"))?;
        } else if let Some(host) = host {
            task.seen = Some(self.seen(None));
            // Else the one that waited has been cancelled just now, and Lua is on its way home.
            if host.send(ToLua::Run(Box::new(task))).is_err() {
                return Ok(None);
            }
        }
        Ok(Some(Blocks { from, to, is_waiting: false }))
    }
}

/// On the thread of a block that waits for this one.
pub(crate) fn run_task(state: &State, task: Task) {
    let Some(paused) = state.world(World::pause) else { return };
    let (done, desk) = run(state, task);
    state.world(|w| w.go_on(paused));
    let _ = desk.map(|desk| desk.send.send(FromLua::Done(Box::new(done))));
}

fn run(state: &State, task: Task) -> (Done, Option<Desk>) {
    static RUNS: AtomicU64 = AtomicU64::new(1);
    let Task { mut job, progress, process, notes, desk, seen } = task;
    let is_check = job.work.is_check;
    let timers = state.world(|w| {
        let (limit, most) = match job.timer {
            Some((id, _)) if job.work.is_table && id != TABLE_MAIN => (TABLE_LIMIT, timers::MOST_WAIT),
            Some(_) if !job.work.is_table => (timers::LIMIT, timers::MOST_WAIT),
            _ => (LIMIT, MOST_WAIT),
        };
        w.until = Instant::now() + limit;
        (w.writing.may_wait, w.writing.most_wait) = (most, most);
        w.writing.owner = if is_check { 0 } else { job.number };
        w.progress = progress;
        let assembled = std::mem::take(&mut job.assembled);
        let journal = process.map(|process| Journal::new(job.name.clone(), process, &w.writing, notes, assembled));
        w.writing.journal = journal.filter(|_| !is_check);
        (w.writing.run, w.writing.turned) = (RUNS.fetch_add(1, Relaxed), 0);
        w.writing.boxes = 0;
        w.block = Some(job.work.clone());
        w.desk = Some(desk);
        if let Some(seen) = seen {
            let _ = w.see(seen);
        }
        if let Some(records) = &mut w.records
            && job.timer.is_none()
        {
            records.busy.extend(job.entry);
        }
        w.timers_of(w.writing.owner)
    });
    let mut problem = None;
    let ran = match &job.timer {
        Some((id, _)) => {
            problem = run_timer(state, *id, &job.leave);
            Ok(Ran::Done(Vec::new(), job.leave.clone()))
        }
        None => run_all(state, &job),
    };
    let after = state.world(|w| {
        w.progress = Default::default();
        (w.writing.may, w.writing.only) = (false, None);
        if is_check || ran.is_err() || w.writing.halt.is_some() {
            w.restore_timers(timers.unwrap_or_default());
        }
        let changes = w.take_changes();
        if !changes.edits.is_empty() {
            // The table itself may never get them.
            w.records = None;
        }
        ((w.writing.halt.take(), w.block.take(), w.writing.journal.take()), changes, w.desk.take())
    });
    let ((halt, work, journal), changes, desk) = after.unwrap_or_default();
    let ran = match (halt, ran) {
        (None, ran) => ran,
        // Whatever the block made of being stopped.
        (Some(halt), _) => {
            let mut extra = job.extra.clone();
            if let Halt::Unseen(chunk) = halt {
                extra.push(chunk);
            }
            if let Some((_, text)) = &job.timer
                && !job.work.is_table
            {
                // To show the code of the cheat that it belongs to.
                let of = |section| read(text, section).map(|draft| draft.blocks()).unwrap_or_default();
                (job.blocks, job.later) = (of(Section::Enable), of(Section::Disable));
            }
            ask(state, &job, extra).map(Ran::Asks)
        }
    };
    let done = ran.map(|ran| match ran {
        Ran::Done(texts, leave) => {
            let work = Box::new(work.unwrap_or_default());
            Ended::Done { texts, work, journal, leave, changes: Box::new(changes), problem }
        }
        // The journal goes, and with it what was written.
        Ran::Asks(asked) => Ended::Asks(asked),
    });
    (done, desk)
}

enum Ran {
    Done(Vec<String>, Leave),
    Asks(Asked),
}

/// All blocks of a script with the names Lua has for them, those of this section first.
type Named<'a> = Vec<(String, &'a Block)>;

fn compile_all<'a>(state: &State, job: &'a Job) -> Result<Named<'a>, Mistake> {
    let all = job.blocks.iter().chain(&job.later);
    all.map(|block| Ok((compile(state, block, &job.name)?.1, block))).collect()
}

fn own_parts(job: &Job) -> Vec<Part> {
    let now = if job.section == Section::Enable { PartKind::On } else { PartKind::Off };
    [part_of(now, &job.blocks), part_of(PartKind::Off, &job.later)].into_iter().flatten().collect()
}

fn ask(state: &State, job: &Job, extra: Vec<String>) -> Result<Asked, Mistake> {
    let table = job.timer.as_ref().filter(|_| job.work.is_table).map(|(_, code)| block_of(code));
    let reach = match &table {
        Some(block) => {
            let part = Part { kind: PartKind::Table, name: String::new(), code: code_of(block).into() };
            reach(state, vec![part], &[(TABLE_CHUNK.into(), block)], &extra)
        }
        None => reach(state, own_parts(job), &compile_all(state, job)?, &extra),
    };
    let mut writes = Vec::new();
    for part in &reach.parts {
        writes.extend(writers(state, &part.code));
        writes.extend(changes_in(&part.code));
    }
    writes.sort_by_key(|name| (WRITERS.iter().position(|w| w == name).unwrap_or(usize::MAX), *name));
    writes.dedup();
    Ok(Asked { parts: reach.parts, code: Arc::new(reach.code), writes, extra })
}

fn run_all(state: &State, job: &Job) -> Result<Ran, Mistake> {
    let mut all: Vec<Word> = job.blocks.iter().flat_map(|b| words(&b.code)).collect();
    let now = all.len();
    all.extend(job.later.iter().flat_map(|b| words(&b.code)));
    let own: HashSet<&str> = all.iter().filter(|w| w.is_new).map(|w| w.name).collect();
    // What is about to run. A function may never be called: then what it names does not matter, and else the call
    // says what is missing, and all is put back. `[DISABLE]` is looked at as a whole: it has to work.
    let is_certain = |(i, word): &(usize, &Word)| *i >= now || !word.in_function;
    // First what is certain, so that nothing runs in vain.
    for (_, word) in all.iter().enumerate().filter(is_certain) {
        if !own.contains(word.name) && is_missing(state, word.name) {
            return Err(Mistake { line: Some(word.line), text: lacks(word.name) });
        }
    }
    let named = compile_all(state, job)?;
    let mut leave = job.leave.clone();
    if !job.work.is_check {
        let mut only = None;
        match &leave {
            Leave::None => {
                if own_parts(job).iter().any(|p| !writers(state, &p.code).is_empty() || surely_changes(&p.code)) {
                    return Ok(Ran::Asks(ask(state, job, job.extra.clone())?));
                }
            }
            Leave::Any => {
                // Turning it off is allowed by this as well, should the setting be another one by then.
                leave = Leave::For(Arc::new(reach(state, own_parts(job), &named, &job.extra).code));
            }
            Leave::For(allowed) => {
                let reach = reach(state, own_parts(job), &named, &job.extra);
                // It may have changed since the question.
                if !reach.code.is_subset(allowed) {
                    return Ok(Ran::Asks(ask(state, job, job.extra.clone())?));
                }
                only = Some(reach.chunks);
            }
        }
        state.world(|w| (w.writing.may, w.writing.only) = (!matches!(leave, Leave::None), only));
    }
    let run = |b| run_one(state, b, job);
    let texts = job.blocks.iter().map(run).collect::<Result<_, _>>()?;
    // By now the names exist that the blocks above gave. Those have done their work, except in a check.
    let from = if job.work.is_check { 0 } else { now };
    let nil = |name: &str| matches!(state.lua.globals().raw_get::<Value>(name), Ok(Value::Nil));
    let rest = all.iter().enumerate().skip(from).filter(is_certain);
    for (_, word) in rest.filter(|(_, w)| w.is_called && !own.contains(w.name)) {
        if nil(word.name) {
            return Err(Mistake { line: Some(word.line), text: neither(word.name) });
        }
    }
    Ok(Ran::Done(texts, leave))
}

/// Whether a block cannot use this, unless the table has something of its own by that name.
fn is_missing(state: &State, name: &str) -> bool {
    match (state.missing.raw_get::<Value>(name), state.lua.globals().raw_get::<Value>(name)) {
        (Ok(Value::Nil), _) | (Err(_), _) => false,
        (Ok(missing), Ok(now)) => missing == now,
        _ => true,
    }
}

/// The function, and the name that Lua gives its lines. `owner` is what the script is called.
fn compile(state: &State, block: &Block, owner: &str) -> Result<(Function, String), Mistake> {
    // Functions of a block live on, may fail when another one calls them, and are shown before they write.
    static COUNT: AtomicU64 = AtomicU64::new(1);
    let code = code_of(block);
    let name = state.world(|w| {
        // The same code twice is the same: turned on and off again and again it takes no more room.
        let old = w
            .chunks
            .iter()
            .find(|(chunk, (owned, old))| **old == *code && owned == owner && w.lines.get(*chunk) == Some(&block.line));
        if let Some((chunk, _)) = old {
            return chunk.clone();
        }
        let name = format!("block{}", COUNT.fetch_add(1, Relaxed));
        w.chunks.insert(name.clone(), (owner.to_string(), code.into()));
        w.lines.insert(name.clone(), block.line);
        name
    });
    let name = name.ok_or("Lua is in use")?;
    // On the line of `{$lua}`, so that the others keep their numbers.
    let start = "\n".repeat(block.line - 1);
    let rest = block.code.strip_prefix(&start).unwrap_or(&block.code);
    let code = format!("{start}local memrec, syntaxcheck = ...;{rest}");
    let chunk = state.lua.load(code).set_name(format!("={name}")).set_mode(mlua::chunk::ChunkMode::Text);
    let function = chunk.into_function().map_err(|e| mistake(&e.to_string(), &name, block))?;
    Ok((function, name))
}

/// Looks for mistakes in how Lua is written. Nothing of it runs.
pub(crate) fn read_through(code: &str) -> Result<(), Mistake> {
    let lua = Lua::new_with(mlua::StdLib::NONE, Default::default()).map_err(|e| e.to_string())?;
    let chunk = lua.load(code).set_name(format!("={TABLE_CHUNK}")).set_mode(mlua::chunk::ChunkMode::Text);
    let block = Block { line: 1, code: String::new() };
    chunk.into_function().map(|_| ()).map_err(|e| mistake(&e.to_string(), TABLE_CHUNK, &block))
}

fn run_one(state: &State, block: &Block, job: &Job) -> Result<String, Mistake> {
    let (function, name) = compile(state, block, &job.name)?;
    let result = function.call::<Value>((job.entry.map(Record), job.work.is_check));
    // The block may have caught it, but what it does then is not what it was written for.
    if let Some(denied) = state.world(|w| w.block.as_ref()?.denied.clone()).flatten() {
        let line = result.err().and_then(|e| mistake(&e.to_string(), &name, block).line);
        return Err(Mistake { line: line.or(Some(block.line)), text: lacks(&denied) });
    }
    let text = match result.map_err(|e| mistake(&e.to_string(), &name, block))? {
        Value::String(text) => text.to_string_lossy(),
        Value::Integer(number) => number.to_string(),
        Value::Number(number) => number.to_string(),
        // As tables expect.
        _ => String::new(),
    };
    if text.len() > MOST_TEXT {
        return Err(Mistake { line: Some(block.line), text: "this Lua returned too much text".into() });
    }
    Ok(text)
}

/// Says in the lines of the script what Lua says with a stack below it.
fn mistake(problem: &str, name: &str, block: &Block) -> Mistake {
    let first = problem.lines().find(|l| !l.trim().is_empty()).unwrap_or(problem);
    let first = ["runtime error: ", "syntax error: ", "memory error: "]
        .iter()
        .fold(first, |text, kind| text.strip_prefix(kind).unwrap_or(text));
    // `name:12: text`
    let place = |text: &str| -> Option<(String, usize, String)> {
        let (chunk, rest) = text.split_once(':')?;
        let (line, rest) = rest.split_once(':')?;
        let is_ours = chunk == "line" || chunk.strip_prefix("block").is_some_and(|n| n.parse::<u64>().is_ok());
        is_ours.then_some((chunk.to_string(), line.parse().ok()?, rest.trim().to_string()))
    };
    let called = || {
        let own = format!("{name}:");
        let after = problem.match_indices(&own).map(|(at, _)| &problem[at + own.len()..]);
        let number = |text: &str| text.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
        after.filter_map(number).next().unwrap_or(block.line)
    };
    let reworded = |text: &str| if text.contains("attempt to call") { plain(text) } else { text.to_string() };
    let (line, text) = match place(first) {
        Some((chunk, line, text)) if chunk == name => (line, reworded(&text)),
        Some((chunk, line, text)) => {
            let place = if chunk == "line" { "the table's Lua script" } else { "the Lua of another script" };
            (called(), format!("in line {line} of {place}: {}", reworded(&text)))
        }
        None => (called(), reworded(first)),
    };
    Mistake { line: Some(line), text }
}

/// A name in Lua code that does not belong to another one, as `b` does in `a.b`.
pub(crate) struct Word<'a> {
    pub name: &'a str,
    line: usize,
    pub is_called: bool,
    /// The code gives it a meaning of its own here.
    pub is_new: bool,
    /// It belongs to what is before the dot.
    pub is_part: bool,
    /// It is in the body of a function, which runs only when that is called.
    pub in_function: bool,
}

/// All of those outside comments and texts.
pub(crate) fn words(code: &str) -> Vec<Word<'_>> {
    let mut all = parts(code);
    all.retain(|word| !word.is_part);
    all
}

/// The same with those that do belong to another one.
pub(crate) fn parts(code: &str) -> Vec<Word<'_>> {
    const OWN: &str = " and break do else elseif end false for function goto if in local nil not or repeat return then \
                       true until while ";
    let bytes = code.as_bytes();
    let mut out: Vec<Word> = Vec::new();
    let (mut at, mut line) = (0, 1);
    // What came before: the last sign or word, and whether names are being made (`local a, b`, `function f(a, b)`).
    let mut before = "";
    let mut makes = false;
    // What is open here and closed by `end` or `until`, and whether it is a function.
    let mut open: Vec<bool> = Vec::new();
    // How long a `[[` or `[==[` here goes on.
    let long = |at: usize| {
        let level = bytes.get(at + 1..)?.iter().take_while(|b| **b == b'=').count();
        (bytes[at] == b'[' && bytes.get(at + 1 + level) == Some(&b'[')).then(|| {
            let close = format!("]{}]", "=".repeat(level));
            code[at..].find(&close).map_or(code.len(), |n| at + n + close.len())
        })
    };
    while at < bytes.len() {
        let c = bytes[at];
        let mut end = at + 1;
        if c == b'-' && bytes.get(at + 1) == Some(&b'-') {
            let line_end = code[at..].find('\n').map_or(code.len(), |n| at + n);
            end = if at + 2 < bytes.len() { long(at + 2).unwrap_or(line_end) } else { code.len() };
        } else if c.is_ascii_whitespace() {
        } else if c == b'"' || c == b'\'' {
            while end < bytes.len() && bytes[end] != c {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            end = (end + 1).min(bytes.len());
            before = "text";
        } else if let Some(text_end) = long(at) {
            end = text_end;
            before = "text";
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            while bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
                end += 1;
            }
            let name = &code[at..end];
            match name {
                "function" => open.push(true),
                "if" | "do" | "repeat" => open.push(false),
                "end" | "until" => _ = open.pop(),
                _ => {}
            }
            if OWN.contains(&format!(" {name} ")) {
                makes = matches!(name, "local" | "function" | "for");
            } else if !c.is_ascii_digit() {
                let is_part = matches!(before, "." | ":");
                let rest = code[end..].trim_start();
                let is_field = matches!(before, "{" | "," | ";");
                let is_set = rest.starts_with('=') && !rest.starts_with("==");
                // `{ sleep = 1 }` does not mean the function.
                if !(is_set && is_field) || makes {
                    out.push(Word {
                        name,
                        line,
                        is_called: rest.starts_with(['(', '"', '\'', '{']) || rest.starts_with("[["),
                        is_new: makes || is_set,
                        is_part,
                        in_function: open.contains(&true),
                    });
                }
            }
            before = name;
        } else {
            // Not in the middle of a letter that takes several bytes.
            while !code.is_char_boundary(end) {
                end += 1;
            }
            before = &code[at..end];
            // `..` before a name is not a dot.
            if before == "." && bytes.get(at + 1) == Some(&b'.') {
                end = at + 2;
                before = "..";
            }
            makes &= matches!(before, "," | "(" | ".");
        }
        line += code[at..end].matches('\n').count();
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn names_in_lua_are_told_apart() {
        let code = "local a, b = sleep(1), c.pause\n\
                    -- beep()\n\
                    --[[ beep()\n]] print 'beep()' x = [==[ beep() ]==]\n\
                    function f(cb) cb{} return 'it\\'s'..queue end\n\
                    t = { split = 1, y:focus() }";
        let all = words(code);
        let of = |wanted: fn(&super::Word) -> bool| {
            all.iter().filter(|w| wanted(w)).map(|w| (w.name, w.line)).collect::<Vec<_>>()
        };
        assert_eq!(of(|w| w.is_new), [("a", 1), ("b", 1), ("x", 4), ("f", 5), ("cb", 5), ("t", 6)]);
        assert_eq!(of(|w| w.is_called), [("sleep", 1), ("print", 4), ("f", 5), ("cb", 5)]);
        assert!(all.iter().any(|w| w.name == "queue"));
        assert!(all.iter().all(|w| !["beep", "pause", "split", "focus"].contains(&w.name)));
        let code = "a() function f() b() if c then d() end for i in e() do end repeat until g() end h()\n\
                    q(function() j() end) k() while l do function m.n() end end o()";
        let inside: Vec<_> = words(code).iter().filter(|w| w.in_function).map(|w| w.name).collect();
        for name in ["b", "c", "d", "e", "g", "j"] {
            assert!(inside.contains(&name), "{name}");
        }
        assert!(["a", "h", "q", "k", "l", "o"].iter().all(|name| !inside.contains(name)), "{inside:?}");
        // Never past the end, whatever stands there.
        for text in ["--", "'", "'\\", "[", "[=", "[[", "a.", "é..é", "local"] {
            words(text);
        }
    }
}
