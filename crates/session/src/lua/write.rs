//! What Lua in a cheat can do to the game once the user has allowed it: write, and make and give back memory.
//!
//! It happens at once, as tables expect, and so before the Auto Assembler text of the script. A [`Journal`] knows
//! what was there, and puts it back unless the whole script succeeds. Memory is only given back at the very end.
//!
//! Who may write is decided in `lua/consent.rs`; here is where nothing gets past it.

use crate::lua::code::{Assembled, SharedRunning, known_memory};
use crate::lua::table_script::World;
use mlua::{Lua, MultiValue, Table, Value};
use scry_core::Memory;
use scry_core::address::module_named;
use scry_core::process::Process;
use scry_core::scan::Progress;
use scry_core::script::{Outcome, find_all, find_pattern};
use scry_core::value::parse_pattern;
use std::collections::HashSet;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// All that change the game, run code in it, or go on later.
pub(crate) const WRITERS: [&str; 19] = [
    "mono_compile_method",
    "autoAssemble",
    "executeCode",
    "executeCodeEx",
    "createTimer",
    "writeByte",
    "writeBytes",
    "writeShortInteger",
    "writeSmallInteger",
    "writeInteger",
    "writeQword",
    "writePointer",
    "writeFloat",
    "writeDouble",
    "writeString",
    "copyMemory",
    "allocateMemory",
    "deAlloc",
    "speedhack_setSpeed",
];

/// More than any script needs. It has to fit in our own memory as well.
const MOST_WRITTEN: usize = 256 << 20;
const MOST_MEMORY: i64 = 1 << 30;
const MOST_FOUND: usize = 100_000;
const MOST_COPIED: i64 = 16 << 20;

/// What several threads add to, such as the memory that all scripts made.
pub(crate) type Shared<T> = Arc<Mutex<Vec<T>>>;

fn add<T>(to: &Shared<T>, more: impl IntoIterator<Item = T>) {
    to.lock().unwrap_or_else(PoisonError::into_inner).extend(more);
}

/// Something for the user to know about what was put back, and whether it is bad.
pub(crate) type Note = (String, bool);

/// Why the Lua that runs now has to stop and wait for the user.
#[derive(Clone, Debug)]
pub(crate) enum Halt {
    /// It wants to use a function that writes.
    Wants,
    /// It is on its way into code that was not shown, by the name of its chunk.
    Unseen(String),
}

/// What the Lua that runs now may do, and did.
#[derive(Default)]
pub(crate) struct Writing {
    pub may: bool,
    /// The chunks whose code the user has seen. None: any.
    pub only: Option<HashSet<String>>,
    pub halt: Option<Halt>,
    pub journal: Option<Journal>,
    /// Which run this is, to know what is from an earlier one.
    pub run: u64,
    /// Memory that scripts made in this game.
    pub memory: Shared<u64>,
    /// How often it turned others on or off.
    pub turned: usize,
    /// How much longer it may sleep or wait for the game, and how long in all.
    pub may_wait: Duration,
    /// How many boxes this run has shown.
    pub boxes: usize,
    pub most_wait: Duration,
    /// Functions of the game that go on after somebody waited for them.
    pub running: SharedRunning,
    /// The game speed it wants. The session sets it, see `Session::take_in`.
    pub speed: Option<f64>,
    /// The turn of the cheat that it runs for, see `On::number`. Timers are its own.
    pub owner: u64,
}

/// What a script did to the game. Dropped without [`Journal::keep`] it puts everything back.
pub(crate) struct Journal {
    name: String,
    process: Arc<Process>,
    /// Address, bytes before and bytes after.
    writes: Vec<(u64, Vec<u8>, Vec<u8>)>,
    size: usize,
    made: Vec<(u64, u64)>,
    gone: Vec<u64>,
    memory: Shared<u64>,
    notes: Shared<Note>,
    running: SharedRunning,
    /// Threads may run in its memory.
    pub has_threads: bool,
    /// What `autoAssemble` did for this cheat until now, from before this run too.
    pub assembled: Assembled,
    is_kept: bool,
}

impl Journal {
    pub fn new(name: String, process: Arc<Process>, writing: &Writing, notes: Shared<Note>, by: Assembled) -> Self {
        let (memory, running) = (writing.memory.clone(), writing.running.clone());
        Journal {
            name,
            process,
            writes: Vec::new(),
            size: 0,
            made: Vec::new(),
            gone: Vec::new(),
            memory,
            notes,
            running,
            has_threads: false,
            assembled: by,
            is_kept: false,
        }
    }

    /// Takes over what a script did that this Lua ran. `kept`: memory of earlier ones that it knew nothing of.
    pub fn assemble(&mut self, outcome: &Outcome, kept: Vec<(u64, Vec<String>)>) -> Result<(), String> {
        for (at, old, new) in &outcome.writes {
            self.size += 2 * new.len() + 64;
            self.writes.push((*at, old.clone(), new.clone()));
        }
        // Each piece of memory once, with all the names in it.
        let starts: Vec<u64> = outcome.traces.blocks().iter().map(|b| b.0).collect();
        for start in &starts {
            let inside = outcome.allocs.iter().filter(|a| starts.iter().filter(|s| **s <= a.1).max() == Some(start));
            if let Some(end) = inside.map(|a| a.1 + a.2 as u64).max()
                && !self.assembled.has(*start)
            {
                self.made.push((*start, end));
            }
        }
        self.gone.extend(&outcome.freed);
        let memory = known_memory(&self.memory, &self.made);
        self.assembled.add(&self.process, outcome, kept, &memory);
        // It has happened, so it is known by now, and put back.
        if self.size > MOST_WRITTEN { Err("this Lua writes too much".into()) } else { Ok(()) }
    }

    fn write(&mut self, at: u64, bytes: Vec<u8>) -> Result<bool, String> {
        self.size += 2 * bytes.len() + 64;
        if self.size > MOST_WRITTEN {
            return Err("this Lua writes too much".into());
        }
        let Some(old) = self.process.read_vec(at, bytes.len()) else { return Ok(false) };
        if self.process.write(at, &bytes).is_err() {
            return Ok(false);
        }
        match self.writes.last_mut() {
            // Again and again in a loop.
            Some(last) if last.0 == at && last.2 == old => {
                self.size -= 2 * bytes.len() + 64;
                last.2 = bytes;
            }
            _ => self.writes.push((at, old, bytes)),
        }
        Ok(true)
    }

    fn make(&mut self, size: usize, near: Option<u64>) -> Option<u64> {
        let at = self.process.alloc(size, near).ok()?;
        self.made.push((at, at + size as u64));
        Some(at)
    }

    /// False for what no script made: the game's own memory is not to be taken from it.
    fn give_back(&mut self, at: u64) -> bool {
        let is_known = self.made.iter().any(|m| m.0 == at)
            || self.memory.lock().unwrap_or_else(PoisonError::into_inner).contains(&at);
        if is_known && !self.gone.contains(&at) {
            self.gone.push(at);
        }
        is_known
    }

    /// The script is on, or off: from here on it all stays.
    pub fn keep(mut self) -> Assembled {
        self.is_kept = true;
        let mut memory = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        memory.extend(self.made.iter().map(|m| m.0));
        memory.retain(|at| !self.gone.contains(at));
        self.running.lock().unwrap_or_else(PoisonError::into_inner).free(&self.process, &self.gone);
        std::mem::take(&mut self.assembled)
    }

    fn put_back(&mut self) {
        if !self.process.is_alive() {
            return;
        }
        let mut left = Vec::new();
        for (at, old, new) in self.writes.iter().rev() {
            // What the game has written there meanwhile is its own.
            let is_ours = self.process.read_vec(*at, new.len()).as_ref() == Some(new);
            if !is_ours || self.process.write(*at, old).is_err() {
                left.push(*at);
            }
        }
        let is_own = |at: u64| self.made.iter().any(|m| at >= m.0 && at < m.1);
        left.retain(|at| !is_own(*at));
        left.sort();
        left.dedup();
        if !left.is_empty() {
            let mut places = left.iter().take(5).map(|at| format!("{at:X}")).collect::<Vec<_>>().join(", ");
            if left.len() > 5 {
                places += &format!(" and {} more", left.len() - 5);
            }
            let why = "because the game has changed or freed that since";
            let text = format!("{}: what its Lua wrote was put back, but not at {places}, {why}", self.name);
            add(&self.notes, [(text, true)]);
        }
        // Until just now the game may have been led there.
        let is_led_there = self.has_threads || self.writes.iter().any(|w| !is_own(w.0));
        if !is_led_there {
            self.made.iter().for_each(|m| _ = self.process.free(m.0));
        } else if !self.made.is_empty() {
            let text = "the memory that its Lua made stays until the game ends, in case the game still uses it";
            add(&self.notes, [(format!("{}: {text}", self.name), false)]);
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        if !self.is_kept {
            self.put_back();
        }
    }
}

/// A check acts as if it wrote: what it reads afterwards is what it would find.
#[derive(Clone, Default)]
pub(crate) struct Pretend {
    writes: Vec<(u64, Vec<u8>)>,
    pub made: Vec<(u64, u64)>,
    pub written: usize,
}

impl Pretend {
    fn write(&mut self, at: u64, bytes: Vec<u8>) -> Result<(), String> {
        self.written += bytes.len();
        // Each read goes through all of them.
        if self.writes.len() >= 10_000 || self.written > MOST_WRITTEN {
            return Err("this Lua writes too much for a check".into());
        }
        self.writes.push((at, bytes));
        Ok(())
    }

    pub(crate) fn make(&mut self, size: usize, near: Option<u64>) -> u64 {
        let next = self.made.last().map_or(near.unwrap_or(0x1000_0000).wrapping_add(0x200_0000), |m| m.1);
        let at = next.wrapping_add(0xffff) & !0xffff;
        self.made.push((at, at.saturating_add(size as u64)));
        at
    }

    /// What is there, with what was written over it.
    pub fn over(&self, at: u64, len: usize, there: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let end = at.saturating_add(len as u64);
        let is_made = self.made.iter().any(|m| at >= m.0 && end <= m.1);
        let mut bytes = if is_made { vec![0; len] } else { there? };
        for (from, new) in &self.writes {
            let (first, last) = (at.max(*from), end.min(from + new.len() as u64));
            if first < last {
                let new = &new[(first - from) as usize..(last - from) as usize];
                bytes[(first - at) as usize..(last - at) as usize].copy_from_slice(new);
            }
        }
        Some(bytes)
    }
}

impl World {
    /// Nothing that changes the game gets past this.
    pub fn may_write(&mut self, name: &str) -> Result<(), String> {
        self.on_time()?;
        let Some(block) = &self.block else {
            return Err(format!("{name} is only for cheats: a table's own script cannot change the game"));
        };
        if block.denied.is_some() {
            return Err("this script cannot run".into());
        }
        if !block.is_check && !self.writing.may {
            self.writing.halt = Some(Halt::Wants);
            return Err(format!("{name} needs the user's yes first"));
        }
        Ok(())
    }

    /// False when nothing can be written there, as tables expect.
    pub fn write(&mut self, name: &str, at: &Value, bytes: Vec<u8>) -> Result<bool, String> {
        self.may_write(name)?;
        let Some(at) = self.place(at) else {
            return match at {
                Value::String(at) => Err(format!("{name}: {} is not known", at.to_string_lossy())),
                _ => Ok(false),
            };
        };
        if bytes.is_empty() {
            return Ok(true);
        }
        match &mut self.block {
            Some(block) if block.is_check => {
                let there = self.process.as_ref().and_then(|p| p.read_vec(at, bytes.len()));
                if block.pretend.over(at, bytes.len(), there).is_none() {
                    return Ok(false);
                }
                block.pretend.write(at, bytes).map(|()| true)
            }
            _ => self.writing.journal.as_mut().ok_or("attach to a game first")?.write(at, bytes),
        }
    }
}

pub(crate) fn change<R>(lua: &Lua, work: impl FnOnce(&mut World) -> Result<R, String>) -> mlua::Result<R> {
    let mut world = lua.app_data_mut::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))?;
    work(&mut world).map_err(mlua::Error::runtime)
}

/// The leave comes first: without it a wrong value is not worth a word.
fn integer(lua: &Lua, name: &str, value: Value) -> mlua::Result<i64> {
    change(lua, |w| w.may_write(name))?;
    let kind = value.type_name();
    // A number with a fraction loses it, as tables expect.
    if let Value::Number(n) = value {
        return Ok(n as i64);
    }
    lua.coerce_integer(value)?.ok_or_else(|| mlua::Error::runtime(format!("{name}: a number is needed, not {kind}")))
}

fn number(lua: &Lua, name: &str, value: Value) -> mlua::Result<f64> {
    change(lua, |w| w.may_write(name))?;
    let kind = value.type_name();
    lua.coerce_number(value)?.ok_or_else(|| mlua::Error::runtime(format!("{name}: a number is needed, not {kind}")))
}

pub(crate) fn setup(lua: &Lua, native: &Table) -> mlua::Result<()> {
    let globals = lua.globals();
    let sizes = [("writeByte", 1), ("writeShortInteger", 1), ("writeSmallInteger", 2), ("writeInteger", 4)];
    for (name, size) in sizes.into_iter().chain([("writeQword", 8), ("writePointer", 0)]) {
        let write = move |lua: &Lua, (at, value): (Value, Value)| {
            let bytes = integer(lua, name, value)?.to_le_bytes();
            change(lua, |w| {
                let own = w.process.as_ref().map_or(8, |p| p.pointer_size());
                w.write(name, &at, bytes[..if size == 0 { own } else { size }].to_vec())
            })
        };
        globals.set(name, lua.create_function(write)?)?;
    }
    for (name, is_double) in [("writeFloat", false), ("writeDouble", true)] {
        let write = move |lua: &Lua, (at, value): (Value, Value)| {
            let value = number(lua, name, value)?;
            let bytes = if is_double { value.to_le_bytes().to_vec() } else { (value as f32).to_le_bytes().to_vec() };
            change(lua, |w| w.write(name, &at, bytes))
        };
        globals.set(name, lua.create_function(write)?)?;
    }
    // The bytes one by one, or in a table.
    let write = |lua: &Lua, (at, first, rest): (Value, Value, MultiValue)| {
        let name = "writeBytes";
        let mut bytes = Vec::new();
        if let Value::Table(table) = first {
            change(lua, |w| w.may_write(name))?;
            for i in 1..=table.raw_len() {
                bytes.push(integer(lua, name, table.raw_get(i)?)? as u8);
            }
        } else {
            for value in std::iter::once(first).chain(rest) {
                bytes.push(integer(lua, name, value)? as u8);
            }
        }
        change(lua, |w| w.write(name, &at, bytes))
    };
    globals.set("writeBytes", lua.create_function(write)?)?;
    // Without a zero at its end, as tables expect.
    let write = |lua: &Lua, (at, text, wide): (Value, Value, Option<bool>)| {
        let name = "writeString";
        change(lua, |w| w.may_write(name))?;
        let text = lua.coerce_string(text)?.ok_or_else(|| mlua::Error::runtime("writeString: a text is needed"))?;
        let bytes = match wide.unwrap_or(false) {
            true => text.to_string_lossy().encode_utf16().flat_map(u16::to_le_bytes).collect(),
            false => text.as_bytes().to_vec(),
        };
        change(lua, |w| w.write(name, &at, bytes))
    };
    globals.set("writeString", lua.create_function(write)?)?;

    let make = |lua: &Lua, (size, near, _): (Value, Value, Value)| {
        let name = "allocateMemory";
        let size = integer(lua, name, size)?;
        change(lua, |w| {
            if !(1..=MOST_MEMORY).contains(&size) {
                return Err(format!("{name}: {size} is not a size"));
            }
            let near = w.place(&near).filter(|at| *at != 0);
            match &mut w.block {
                Some(block) if block.is_check => Ok(Some(block.pretend.make(size as usize, near) as i64)),
                _ => {
                    let journal = w.writing.journal.as_mut().ok_or("attach to a game first")?;
                    Ok(journal.make(size as usize, near).map(|at| at as i64))
                }
            }
        })
    };
    globals.set("allocateMemory", lua.create_function(make)?)?;
    let give = |lua: &Lua, (at, _): (Value, Value)| {
        change(lua, |w| {
            w.may_write("deAlloc")?;
            let Some(at) = w.place(&at) else { return Ok(false) };
            match (&w.block, &mut w.writing.journal) {
                (Some(block), _) if block.is_check => Ok(true),
                (_, Some(journal)) => Ok(journal.give_back(at)),
                _ => Ok(false),
            }
        })
    };
    globals.set("deAlloc", lua.create_function(give)?)?;

    // Within the game only. The methods that copy from or to the original's own memory are not here.
    let copy = |lua: &Lua, (from, size, to, method): (Value, Value, Value, Option<i64>)| {
        let name = "copyMemory";
        let size = integer(lua, name, size)?;
        change(lua, |w| {
            if method.unwrap_or(0) != 0 {
                return Err(format!("{name}: only from the game to the game"));
            }
            if !(1..=MOST_COPIED).contains(&size) {
                return Err(format!("{name}: {size} is not a size"));
            }
            let size = size as usize;
            let Some(bytes) = w.read(&from, size) else { return Ok(None) };
            let to = match to {
                Value::Nil => match &mut w.block {
                    Some(block) if block.is_check => block.pretend.make(size, None),
                    _ => {
                        let journal = w.writing.journal.as_mut().ok_or("attach to a game first")?;
                        let Some(at) = journal.make(size, None) else { return Ok(None) };
                        at
                    }
                },
                to => match w.place(&to) {
                    Some(at) => at,
                    None => return Ok(None),
                },
            };
            let done = w.write(name, &Value::Integer(to as i64), bytes)?;
            Ok(done.then_some(to as i64))
        })
    };
    globals.set("copyMemory", lua.create_function(copy)?)?;

    let speed = |lua: &Lua, value: Value| {
        let name = "speedhack_setSpeed";
        let speed = number(lua, name, value)?;
        change(lua, |w| {
            scry_core::speed::check(speed)?;
            if !w.block.as_ref().is_some_and(|block| block.is_check) {
                w.writing.speed = Some(speed);
            }
            Ok(())
        })
    };
    globals.set("speedhack_setSpeed", lua.create_function(speed)?)?;

    native.set("scan", lua.create_function(scan)?)?;
    native.set("run", lua.create_function(|lua, ()| change(lua, |w| Ok(w.writing.run)))?)?;
    let is_foreign = |lua: &Lua, born: Option<u64>| {
        change(lua, |w| Ok(w.writing.only.is_some() && born.is_none_or(|b| b != w.writing.run)))
    };
    native.set("is_foreign", lua.create_function(is_foreign)?)
}

/// Where a pattern is: in one module or everywhere, the first or all, and in memory with these properties: `+X-W`.
/// The last two are from where to where.
type Scan = (Option<String>, String, Option<String>, Option<i64>, Option<String>, bool, Option<i64>, Option<i64>);

fn scan(lua: &Lua, (module, pattern, flags, align, by, is_all, from, to): Scan) -> mlua::Result<Option<Vec<i64>>> {
    let fail = mlua::Error::runtime;
    let pattern = parse_pattern(&pattern).map_err(fail)?;
    let (process, modules, progress) = change(lua, |w| {
        w.on_time()?;
        let process = w.process.clone().ok_or("attach to a game first")?;
        Ok((process, w.modules.clone(), w.progress.clone()))
    })?;
    let mut bounds = (from.map_or(0, |at| at as u64), to.map_or(u64::MAX, |at| at as u64));
    if let Some(name) = module {
        let Some(module) = module_named(&modules, &process.name, &name) else { return Ok(None) };
        bounds = (module.base, module.base + module.size);
    }
    let flags = flags.unwrap_or_default().to_uppercase();
    let fits = |is_so: bool, letter: char| {
        let sign = flags.find(letter).and_then(|at| flags[..at].chars().last());
        !(sign == Some('+') && !is_so || sign == Some('-') && is_so)
    };
    let regions = process.regions();
    let places = regions.iter().filter(|r| fits(r.executable, 'X') && fits(r.writable, 'W'));
    let places = places.map(|r| (r.base.max(bounds.0), (r.base + r.size).min(bounds.1))).filter(|p| p.0 < p.1);
    // Regions that touch are one, or a match across them would be missed.
    let mut joined: Vec<(u64, u64)> = Vec::new();
    for (from, to) in places {
        match joined.last_mut() {
            Some(last) if last.1 == from => last.1 = to,
            _ => joined.push((from, to)),
        }
    }
    let start = Instant::now();
    // Its own numbers, so that nobody takes them for those of a search in the script.
    let own = Progress::default();
    let found = std::thread::scope(|threads| {
        let work = threads.spawn(|| match is_all {
            true => find_all(&*process, &joined, &pattern, MOST_FOUND, &own),
            false => Some(find_pattern(&*process, &joined, &pattern, &own).into_iter().collect()),
        });
        while !work.is_finished() {
            if progress.cancel.load(Relaxed) {
                own.cancel.store(true, Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        work.join().unwrap_or_default()
    });
    // A big game takes longer than Lua by itself may.
    change(lua, |w| {
        w.until += start.elapsed();
        w.on_time()
    })?;
    let mut found = found.ok_or_else(|| fail("this pattern is in too many places".to_string()))?;
    let by = by.unwrap_or_default();
    match align {
        // Only addresses that can be divided by it, or that end in it.
        Some(1) => {
            let number = u64::from_str_radix(by.trim(), 16).ok().filter(|by| *by > 0);
            let by = number.ok_or_else(|| fail(format!("'{by}' is no alignment")))?;
            found.retain(|at| at % by == 0);
        }
        Some(2) => found.retain(|at| format!("{at:X}").ends_with(&by.trim().to_uppercase())),
        _ => {}
    }
    Ok((!found.is_empty()).then(|| found.into_iter().map(|at| at as i64).collect()))
}
