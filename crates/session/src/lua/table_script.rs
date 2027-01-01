//! The table's own Lua script: it names places in the game that move every time it runs.
//!
//! The user is asked before it runs, each time a table is opened. After a yes it may do what the Lua of a cheat may,
//! and runs the same way (`lua/block.rs`): on a thread of its own, for which the state is away then. It and its timers
//! are never undone when they fail, and go on in the next game.

use crate::Session;
use crate::lua::block::Work;
use crate::lua::code::Assembled;
use crate::lua::consent::{Asked, Leave, Part, PartKind, code_of, is_chunk, writers};
use crate::lua::mono::Mono;
use crate::lua::records::{List, Records, changes_in};
use crate::lua::timers::{TABLE_MAIN, Timer};
use crate::lua::turns::Desk;
use crate::lua::write::{Halt, Writing};
use crate::script::Attempt;
use mlua::debug::DebugEvent;
use mlua::{Function, HookTriggers, IntoLua, Lua, LuaOptions, MultiValue, StdLib, Table, Value, VmState};
use scry_core::Memory;
use scry_core::address::Context;
use scry_core::lua_pattern::{Capture, find, find_plain};
use scry_core::metadata::Metadata;
use scry_core::process::{Module, Process};
use scry_core::scan::Progress;
use scry_core::script::{Block, Section, Traces};
use scry_table::Field;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// A comment or header above a line, `None` where the script said nothing. Empty: hide the table's.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Remark {
    pub comment: Option<String>,
    pub header: Option<String>,
}

/// What the script sees of the program, and what it leaves there.
pub(crate) struct World {
    pub process: Option<Arc<Process>>,
    pub modules: Arc<Vec<Module>>,
    /// The names the game was built with, if they can be read.
    pub metadata: Option<Arc<Metadata>>,
    /// The table's own symbols, by lower case name.
    symbols: HashMap<String, String>,
    /// Names that the table's cheats registered.
    pub registered: HashMap<String, u64>,
    xml: String,
    /// The table's entries, for as long as Lua may look at them.
    pub records: Option<Records>,
    structures: Vec<(String, Vec<Field>)>,
    names: HashMap<String, u64>,
    remarks: HashMap<u64, Remark>,
    /// Goes up when names or remarks change.
    changes: u64,
    /// Who the timers of the table's own script belong to, see `TableRun::number`.
    pub table_number: u64,
    started: Instant,
    pub until: Instant,
    /// The block that runs now, with what it did so far.
    pub block: Option<Work>,
    /// Ends that block when its `cancel` is set.
    pub progress: Arc<Progress>,
    /// The code that Lua knows by these names, and the cheat it is from.
    pub chunks: HashMap<String, (String, Arc<str>)>,
    /// Where in their scripts those start.
    pub lines: HashMap<String, usize>,
    pub writing: Writing,
    /// Those of all cheats.
    pub timers: BTreeMap<u64, Timer>,
    /// To the session, while a block runs.
    pub desk: Option<Desk>,
    /// How many cheats wait for another one that their Lua turned on or off.
    pub depth: usize,
    pub mono: Mono,
}

/// What Lua calls the table's own script.
pub(crate) const TABLE_CHUNK: &str = "line";

/// More than any script needs, and what one that goes wrong cannot fill the memory with: Lua's own limit
/// does not count what we keep.
const MOST_NAMES: usize = 100_000;
const LONGEST: usize = 64 << 10;
const MOST_SAID: usize = 100;

impl World {
    pub fn on_time(&self) -> Result<(), String> {
        if self.writing.halt.is_some() {
            Err("it has to wait for the user".into())
        } else if self.progress.cancel.load(Relaxed) {
            Err("cancelled".into())
        } else if Instant::now() > self.until {
            Err("it took too long".into())
        } else {
            Ok(())
        }
    }

    /// What the Lua of a cheat or the console does, which counts later. None for the table's own script.
    pub fn cheat(&mut self) -> Option<&mut Work> {
        self.block.as_mut().filter(|b| !b.is_table)
    }

    /// What the table's script has named by now, for the session: Lua stays away for longer.
    pub fn named(&self) -> Option<Named> {
        let is_table = self.block.as_ref().is_some_and(|b| b.is_table);
        is_table.then(|| Named { names: self.names.clone(), remarks: self.remarks.clone(), changes: self.changes })
    }

    /// Only those of the table's own script go on in another game.
    pub fn end_cheat_timers(&mut self) {
        let table = self.table_number;
        self.timers.retain(|_, t| t.is_of(table));
    }

    pub fn remark(&mut self, at: u64, is_header: bool, text: String) {
        let remark = self.remarks.entry(at).or_default();
        let part = if is_header { &mut remark.header } else { &mut remark.comment };
        if part.as_ref() != Some(&text) {
            *part = Some(text);
            self.changes += 1;
        }
    }

    /// What Lua made the comment or header at a place, if it did.
    pub fn said(&self, at: u64, is_header: bool) -> Option<String> {
        let now = self.block.as_ref().and_then(|b| b.remarks.iter().rev().find(|r| (r.0, r.1) == (at, is_header)));
        let before = || {
            let remark = self.remarks.get(&at)?;
            if is_header { remark.header.clone() } else { remark.comment.clone() }
        };
        now.map(|r| r.2.clone()).or_else(before)
    }

    pub fn eval(&self, text: &str) -> Option<u64> {
        self.with_context(|c| c.eval(text).ok()).flatten()
    }

    pub fn with_context<R>(&self, work: impl FnOnce(&Context) -> R) -> Option<R> {
        self.with_names(|context, _| work(context))
    }

    /// Only names: `ADD` is not a number here.
    pub fn name(&self, name: &str) -> Option<u64> {
        self.with_names(|_, known| known(name)).flatten()
    }

    fn with_names<R>(&self, work: impl FnOnce(&Context, &dyn Fn(&str) -> Option<u64>) -> R) -> Option<R> {
        let process = self.process.as_deref()?;
        let known = |name: &str| {
            let name = name.to_lowercase();
            if let Some(own) = self.block.as_ref().and_then(|b| b.names.get(&name)) {
                return *own;
            }
            self.names.get(&name).or_else(|| self.registered.get(&name)).copied()
        };
        let pointer_size = process.pointer_size();
        let context = |symbol| Context { memory: process, modules: &self.modules, pointer_size, symbol };
        // A symbol of the table may be defined through one of the others.
        let of_table =
            |name: &str| known(name).or_else(|| context(&known).eval(self.symbols.get(&name.to_lowercase())?).ok());
        let of_game = |name: &str| self.metadata.as_ref()?.find(process, name)?.ok();
        // As the original calls the game itself.
        let of_process = |name: &str| {
            let is_it = name.eq_ignore_ascii_case("$process");
            is_it.then(|| self.modules.iter().find(|m| m.name.eq_ignore_ascii_case(&process.name))).flatten()
        };
        let symbol = |name: &str| of_table(name).or_else(|| of_process(name).map(|m| m.base)).or_else(|| of_game(name));
        Some(work(&context(&symbol), &symbol))
    }

    /// The original takes an address as a number or as text.
    pub fn place(&self, at: &Value) -> Option<u64> {
        match at {
            Value::Integer(at) => Some(*at as u64),
            Value::Number(at) => Some(*at as u64),
            Value::String(text) => self.eval(&text.to_str().ok()?),
            _ => None,
        }
    }

    pub fn read(&self, at: &Value, len: usize) -> Option<Vec<u8>> {
        let at = self.place(at)?;
        let there = self.process.as_ref().and_then(|p| p.read_vec(at, len));
        match &self.block {
            Some(block) if block.is_check => block.pretend.over(at, len, there),
            _ => there,
        }
    }

    /// Lua is on its way into a function from this chunk.
    fn enter(&mut self, source: &str) -> Result<(), String> {
        let Some(only) = &self.writing.only else { return Ok(()) };
        let chunk = source.strip_prefix('=').unwrap_or(source);
        if is_chunk(chunk) && !only.contains(chunk) {
            self.writing.halt.get_or_insert(Halt::Unseen(chunk.to_string()));
        }
        self.on_time()
    }
}

/// What the table's script named, all of it.
pub(crate) struct Named {
    names: HashMap<String, u64>,
    remarks: HashMap<u64, Remark>,
    changes: u64,
}

/// The table's own script, from the question on.
pub(crate) struct TableRun {
    /// See `On::number`.
    pub number: u64,
    pub code: Arc<str>,
    pub leave: Leave,
    /// It is allowed, and runs as soon as Lua is there.
    pub is_next: bool,
    /// What it had assembled in this game.
    pub assembled: Assembled,
}

/// What the question calls it.
const THIS_TABLE: &str = "This table";

/// As the Lua of a script, so that it can be shown and compared like that.
pub(crate) fn block_of(code: &str) -> Block {
    Block { line: 1, code: code.into() }
}

/// Lua itself, which one thread at a time can use.
pub(crate) struct State {
    pub lua: Lua,
    /// What scripts, or only blocks, cannot use yet, by name.
    pub missing: Table,
    /// The types that the table's script made up, by name.
    customs: Table,
}

type Change = Box<dyn FnOnce(&mut World) + Send>;

pub(crate) struct TableScript {
    /// None while a block uses it.
    state: Option<State>,
    /// From where it comes back then.
    home: Option<Receiver<State>>,
    /// What to change once it is back.
    later: Vec<Change>,
    /// What it named, for as long as it is away too.
    names: HashMap<String, u64>,
    remarks: HashMap<u64, Remark>,
    changes: u64,
    /// Without one this only serves the cheats.
    has_source: bool,
    /// Of the table and the game as the script last saw them.
    seen: Option<(u64, u64)>,
    pid: Option<u32>,
    /// What its own types showed last, for while Lua is away.
    shown: RefCell<HashMap<(String, u64), String>>,
}

/// To set up Lua.
const LIMIT: Duration = Duration::from_secs(3);
/// For one value of a type that the script made up.
const LIMIT_CUSTOM: Duration = Duration::from_millis(50);
const MEMORY: usize = 512 << 20;
/// Names of what the original's Lua has and ours does not, or not everything of it.
const NOT_YET: &str = include_str!("not_yet.txt");

pub(crate) fn lacks(name: &str) -> String {
    format!("it needs {name}, which Scry does not have yet")
}

pub(crate) fn neither(name: &str) -> String {
    format!("it needs {name}, which neither this script, its table nor Scry has{OTHER}")
}

pub(crate) const OTHER: &str = ". If another script has it, turn that one on first";

/// Tells in plain words when a script asks for something of the original that is not here.
pub(crate) fn plain(problem: &str) -> String {
    let line = problem.lines().find(|l| !l.trim().is_empty()).unwrap_or(problem);
    let missing = ["global", "field", "method"].iter().find_map(|kind| {
        let (_, rest) = line.split_once(&format!("a nil value ({kind} '"))?;
        rest.split_once('\'')
    });
    match missing {
        // What the original has and we do not fails by name before this, so a function that is not there at all is one
        // that a script of the table makes.
        Some((name, _)) if line.contains(&format!("a nil value (global '{name}'")) => neither(name),
        Some((name, _)) => lacks(name),
        None => line.trim_start_matches("runtime error: ").to_string(),
    }
}

fn number(value: Option<u64>) -> Value {
    value.map_or(Value::Nil, |v| Value::Integer(v as i64))
}

fn world(lua: &Lua) -> mlua::Result<mlua::AppDataRef<'_, World>> {
    lua.app_data_ref::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))
}

/// What a pattern found, as Lua wants to have it.
fn captured(lua: &Lua, text: &[u8], captures: &[Capture], out: &mut Vec<Value>) -> mlua::Result<()> {
    for capture in captures {
        out.push(match *capture {
            Capture::Text(from, to) => Value::String(lua.create_string(&text[from..to])?),
            Capture::Position(at) => Value::Integer(at as i64 + 1),
        });
    }
    Ok(())
}

/// The part of Lua's text functions that has to be able to stop.
fn patterns(lua: &Lua, native: &Table) -> mlua::Result<()> {
    type Find = (mlua::LuaString, mlua::LuaString, Option<i64>, bool, bool);
    let first = |lua: &Lua, (text, pattern, from, is_plain, is_find): Find| {
        let (text, pattern) = (text.as_bytes(), pattern.as_bytes());
        let none = || Ok(MultiValue::from_vec(vec![Value::Nil]));
        let from = match from.unwrap_or(1) {
            n if n < 0 => text.len().saturating_sub(n.unsigned_abs() as usize),
            n => (n as usize).saturating_sub(1),
        };
        if from > text.len() {
            return none();
        }
        if is_find && (is_plain || !pattern.iter().any(|c| b"^$*+?.([%-".contains(c))) {
            let Some(at) = find_plain(&text[from..], &pattern) else { return none() };
            let (start, end) = (from + at, from + at + pattern.len());
            return Ok(MultiValue::from_vec(vec![Value::Integer(start as i64 + 1), Value::Integer(end as i64)]));
        }
        let on_time = || world(lua).map_err(|e| e.to_string())?.on_time();
        let (pattern, only_here) = pattern.strip_prefix(b"^").map_or((&pattern[..], false), |p| (p, true));
        let found = find(&text, pattern, from, None, only_here, &on_time).map_err(mlua::Error::runtime)?;
        let Some(found) = found else { return none() };
        let mut out = Vec::new();
        if is_find {
            out.extend([Value::Integer(found.start as i64 + 1), Value::Integer(found.end as i64)]);
        } else if found.captures.is_empty() {
            captured(lua, &text, &[Capture::Text(found.start, found.end)], &mut out)?;
        }
        captured(lua, &text, &found.captures, &mut out)?;
        Ok(MultiValue::from_vec(out))
    };
    native.set("find", lua.create_function(first)?)?;

    // Counts places from 1, the end is the place after it. Without captures the whole counts as one.
    type Seek = (mlua::LuaString, mlua::LuaString, usize, Option<usize>, bool);
    let seek = |lua: &Lua, (text, pattern, from, last, only_here): Seek| {
        let (text, pattern) = (text.as_bytes(), pattern.as_bytes());
        let on_time = || world(lua).map_err(|e| e.to_string())?.on_time();
        let last = last.map(|at| at - 1);
        let found = find(&text, &pattern, from - 1, last, only_here, &on_time).map_err(mlua::Error::runtime)?;
        let Some(mut found) = found else { return Ok(MultiValue::from_vec(vec![Value::Nil])) };
        if found.captures.is_empty() {
            found.captures.push(Capture::Text(found.start, found.end));
        }
        let mut out = vec![Value::Integer(found.start as i64 + 1), Value::Integer(found.end as i64 + 1)];
        captured(lua, &text, &found.captures, &mut out)?;
        Ok(MultiValue::from_vec(out))
    };
    native.set("seek", lua.create_function(seek)?)
}

fn setup(lua: &Lua) -> mlua::Result<(Table, Table)> {
    let globals = lua.globals();
    // These could bring in more code than what the table shows.
    for name in ["load", "loadstring", "loadfile", "dofile", "require"] {
        globals.set(name, Value::Nil)?;
    }

    for (name, size) in [("readByte", 1), ("readSmallInteger", 2), ("readInteger", 4), ("readQword", 8)] {
        let read = move |lua: &Lua, (at, signed): (Value, Option<bool>)| {
            let Some(mut bytes) = world(lua)?.read(&at, size) else { return Ok(Value::Nil) };
            bytes.resize(8, 0);
            let value = u64::from_le_bytes(bytes.try_into().unwrap());
            let spare = 64 - 8 * size as u32;
            let signed = signed.unwrap_or(false);
            Ok(Value::Integer(if signed { ((value << spare) as i64) >> spare } else { value as i64 }))
        };
        globals.set(name, lua.create_function(read)?)?;
    }
    let pointer = move |lua: &Lua, at: Value| {
        let w = world(lua)?;
        let size = w.process.as_ref().map_or(8, |p| p.pointer_size());
        Ok(number(w.read(&at, size).map(|mut b| {
            b.resize(8, 0);
            u64::from_le_bytes(b.try_into().unwrap())
        })))
    };
    globals.set("readPointer", lua.create_function(pointer)?)?;
    let float = move |lua: &Lua, at: Value| {
        Ok(world(lua)?.read(&at, 4).map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64))
    };
    globals.set("readFloat", lua.create_function(float)?)?;
    let double =
        move |lua: &Lua, at: Value| Ok(world(lua)?.read(&at, 8).map(|b| f64::from_le_bytes(b.try_into().unwrap())));
    globals.set("readDouble", lua.create_function(double)?)?;
    let bytes = move |lua: &Lua, (at, count, as_table): (Value, Option<usize>, Option<bool>)| {
        let count = count.unwrap_or(1);
        let as_table = as_table.unwrap_or(false);
        if count > if as_table { 1 << 26 } else { 4096 } {
            return Err(mlua::Error::runtime("readBytes: too many at once"));
        }
        let Some(bytes) = world(lua)?.read(&at, count) else { return Ok(MultiValue::from_vec(vec![Value::Nil])) };
        if as_table {
            return Ok(MultiValue::from_vec(vec![bytes.into_lua(lua)?]));
        }
        Ok(bytes.into_iter().map(|b| Value::Integer(b as i64)).collect())
    };
    globals.set("readBytes", lua.create_function(bytes)?)?;
    let string = move |lua: &Lua, (at, max, wide): (Value, Option<usize>, Option<bool>)| {
        let (max, wide) = (max.unwrap_or(50).min(1 << 20), wide.unwrap_or(false));
        let bytes = {
            let w = world(lua)?;
            // Near the end of what can be read there may be less than asked for.
            let mut len = max * if wide { 2 } else { 1 };
            loop {
                match w.read(&at, len) {
                    Some(bytes) => break bytes,
                    None if len <= 2 => return Ok(Value::Nil),
                    None => len = len / 4 * 2,
                }
            }
        };
        let text = if wide {
            let units = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0);
            char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect::<String>().into_bytes()
        } else {
            bytes.into_iter().take_while(|b| *b != 0).collect()
        };
        Ok(Value::String(lua.create_string(text)?))
    };
    globals.set("readString", lua.create_function(string)?)?;

    let safe = move |lua: &Lua, at: Value| Ok(number(world(lua)?.place(&at)));
    globals.set("getAddressSafe", lua.create_function(safe)?)?;
    let strict = move |lua: &Lua, at: Value| {
        let found = world(lua)?.place(&at);
        found.map(|a| a as i64).ok_or_else(|| mlua::Error::runtime("getAddress: this place is not known"))
    };
    globals.set("getAddress", lua.create_function(strict)?)?;
    let pid = move |lua: &Lua, ()| Ok(world(lua)?.process.as_ref().map_or(0, |p| p.pid));
    globals.set("getOpenedProcessID", lua.create_function(pid)?)?;
    let is_64 = move |lua: &Lua, ()| Ok(world(lua)?.process.as_ref().is_none_or(|p| p.is_64));
    globals.set("targetIs64Bit", lua.create_function(is_64)?)?;
    let ticks = move |lua: &Lua, ()| Ok(world(lua)?.started.elapsed().as_millis() as i64);
    globals.set("getTickCount", lua.create_function(ticks)?)?;

    let change = |lua: &Lua, work: &mut dyn FnMut(&mut World) -> bool| {
        let mut w = lua.app_data_mut::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))?;
        if work(&mut w) {
            w.changes += 1;
        }
        Ok(())
    };
    let register = move |lua: &Lua, (name, at, _): (String, Value, Option<bool>)| {
        if name.len() > 1000 {
            return Err(mlua::Error::runtime("this name is too long"));
        }
        change(lua, &mut |w| {
            let Some(at) = w.place(&at) else { return false };
            let name = name.to_lowercase();
            if let Some(block) = w.cheat() {
                if block.names.len() < MOST_NAMES {
                    block.names.insert(name, Some(at));
                }
                return false;
            }
            w.names.len() < MOST_NAMES && w.names.insert(name, at) != Some(at)
        })
    };
    globals.set("registerSymbol", lua.create_function(register)?)?;
    let unregister = move |lua: &Lua, name: String| {
        change(lua, &mut |w| {
            let name = name.to_lowercase();
            match w.cheat() {
                Some(block) if block.names.len() < MOST_NAMES => {
                    block.names.insert(name, None);
                    false
                }
                Some(_) => false,
                None => w.names.remove(&name).is_some(),
            }
        })
    };
    globals.set("unregisterSymbol", lua.create_function(unregister)?)?;
    for (name, is_header) in [("setComment", false), ("setHeader", true)] {
        let set = move |lua: &Lua, (at, text): (Value, Option<String>)| {
            let text = text.unwrap_or_default();
            if text.len() > LONGEST {
                return Err(mlua::Error::runtime("this comment is too long"));
            }
            change(lua, &mut |w| {
                let Some(at) = w.place(&at) else { return false };
                let has_room = w.remarks.len() < MOST_NAMES || w.remarks.contains_key(&at);
                match w.cheat() {
                    Some(block) if block.remarks.len() < MOST_NAMES => {
                        block.remarks.push((at, is_header, text.clone()));
                    }
                    Some(_) => {}
                    None if has_room => {
                        w.remark(at, is_header, text.clone());
                    }
                    None => {}
                }
                false
            })
        };
        globals.set(name, lua.create_function(set)?)?;
    }
    for (name, is_header) in [("getComment", false), ("getHeader", true)] {
        let get = move |lua: &Lua, at: Value| {
            let mut w = lua.app_data_mut::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))?;
            Ok(w.place(&at).map(|at| w.note(at, is_header)).unwrap_or_default())
        };
        globals.set(name, lua.create_function(get)?)?;
    }

    let to_string = |lua: &Lua, bytes: Vec<i64>| {
        let bytes: Vec<u8> = bytes.into_iter().map(|b| b as u8).collect();
        lua.create_string(bytes)
    };
    globals.set("byteTableToString", lua.create_function(to_string)?)?;
    let to_bytes = |_: &Lua, text: mlua::LuaString| Ok(text.as_bytes().to_vec());
    globals.set("stringToByteTable", lua.create_function(to_bytes)?)?;

    let native = lua.create_table()?;
    native.set("bytes", lua.create_function(to_bytes)?)?;
    let xml = |lua: &Lua, ()| {
        // Making a text can call the hook, which needs the world for itself.
        let xml = world(lua)?.xml.clone();
        lua.create_string(xml)
    };
    native.set("xml", lua.create_function(xml)?)?;
    native.set("list", lua.create_userdata(List)?)?;
    native.set("structure_count", lua.create_function(|lua, ()| Ok(world(lua)?.structures.len()))?)?;
    let structure = |lua: &Lua, index: usize| -> mlua::Result<(Option<String>, Vec<Table>)> {
        let Some((name, fields)) = world(lua)?.structures.get(index).cloned() else { return Ok((None, Vec::new())) };
        let field = |f: Field| {
            let table = lua.create_table()?;
            table.set("offset", f.offset)?;
            table.set("name", f.description)?;
            table.set("type", f.var_type)?;
            table.set("custom", f.custom.unwrap_or_default())?;
            table.set("size", f.size)?;
            Ok(table)
        };
        Ok((Some(name), fields.into_iter().map(field).collect::<mlua::Result<_>>()?))
    };
    native.set("structure", lua.create_function(structure)?)?;
    let say = move |lua: &Lua, text: mlua::LuaString| {
        let text = text.as_bytes();
        let text = plain(&String::from_utf8_lossy(&text[..text.len().min(LONGEST)]));
        change(lua, &mut |w| {
            let Some(said) = w.block.as_mut().map(|b| &mut b.said) else { return false };
            if said.len() < MOST_SAID {
                said.push(text.clone());
            }
            false
        })
    };
    native.set("say", lua.create_function(say)?)?;
    native.set("not_yet", NOT_YET)?;
    let deny = move |lua: &Lua, name: String| -> mlua::Result<()> {
        change(lua, &mut |w| {
            if let Some(block) = w.cheat() {
                block.denied.get_or_insert(name.clone());
            }
            false
        })?;
        Err(mlua::Error::runtime(lacks(&name)))
    };
    let not_in_block = move |lua: &Lua, name: String| {
        let is_in_block = world(lua)?.block.as_ref().is_some_and(|b| !b.is_table);
        if is_in_block { deny(lua, name) } else { Ok(()) }
    };
    let only_in_block = |lua: &Lua, name: String| match world(lua)?.block {
        Some(_) => Ok(()),
        // It could hold up the window for long.
        None => Err(mlua::Error::runtime(format!("{name} cannot be used here"))),
    };
    native.set("only_in_block", lua.create_function(only_in_block)?)?;
    native.set("deny", lua.create_function(deny)?)?;
    native.set("not_in_block", lua.create_function(not_in_block)?)?;
    let on_time = |lua: &Lua, ()| world(lua)?.on_time().map_err(mlua::Error::runtime);
    native.set("on_time", lua.create_function(on_time)?)?;
    let is_late = |lua: &Lua, ()| Ok(world(lua)?.on_time().is_err());
    native.set("is_late", lua.create_function(is_late)?)?;
    let has_own_length = |_: &Lua, table: Table| match table.metatable() {
        Some(meta) => meta.raw_get::<Value>("__len").map(|len| !len.is_nil()),
        None => Ok(false),
    };
    native.set("has_own_length", lua.create_function(has_own_length)?)?;
    patterns(lua, &native)?;
    crate::lua::write::setup(lua, &native)?;
    crate::lua::code::setup(lua)?;
    crate::lua::mono::setup(lua)?;
    crate::lua::timers::setup(lua, &native)?;
    crate::lua::boxes::setup(lua, &native)?;
    crate::lua::info::setup(lua)?;
    let out = lua.load(include_str!("table_script.lua")).set_name("=scry").call(&native)?;
    // After it, so that these use the text functions that can stop.
    lua.load(include_str!("plain.lua")).set_name("=scry").call::<()>(native)?;
    Ok(out)
}

impl World {
    fn new() -> Self {
        let now = Instant::now();
        World {
            process: None,
            modules: Default::default(),
            metadata: None,
            symbols: HashMap::new(),
            registered: HashMap::new(),
            xml: String::new(),
            records: None,
            structures: Vec::new(),
            names: HashMap::new(),
            remarks: HashMap::new(),
            changes: 0,
            table_number: 0,
            started: now,
            until: now + LIMIT,
            block: None,
            progress: Default::default(),
            chunks: HashMap::new(),
            lines: HashMap::new(),
            writing: Writing::default(),
            timers: BTreeMap::new(),
            desk: None,
            depth: 0,
            mono: Default::default(),
        }
    }
}

impl State {
    fn new(first: World) -> mlua::Result<Self> {
        let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.set_memory_limit(MEMORY)?;
        lua.set_app_data(first);
        let (missing, customs) = setup(&lua)?;
        // For `State::of`.
        lua.set_named_registry_value("missing", &missing)?;
        lua.set_named_registry_value("customs", &customs)?;
        // A script that never ends must not take the program with it. Nor is code to run that writes and was not shown.
        lua.set_global_hook(HookTriggers::new().on_calls().every_nth_instruction(1000), |lua, debug| {
            let done = match debug.event() {
                DebugEvent::Count => world(lua)?.on_time(),
                _ if world(lua)?.writing.only.is_none() => Ok(()),
                _ => {
                    let source = debug.source().source.unwrap_or_default().into_owned();
                    let mut world = lua.app_data_mut::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))?;
                    world.enter(&source)
                }
            };
            done.map(|()| VmState::Continue).map_err(mlua::Error::runtime)
        })?;
        Ok(State { lua, missing, customs })
    }

    /// The same again, for what Lua calls.
    pub fn of(lua: &Lua) -> mlua::Result<Self> {
        let get = |name| lua.named_registry_value::<Table>(name);
        Ok(State { lua: lua.clone(), missing: get("missing")?, customs: get("customs")? })
    }

    /// What the script makes of the bytes at a place. None when it has no such type.
    fn custom(&self, name: &str, at: u64) -> Option<String> {
        let custom = self.customs.raw_get::<Option<Table>>(name).ok()??;
        let (size, show) = (custom.raw_get::<usize>("size").ok()?, custom.raw_get::<Function>("show").ok()?);
        let bytes = self.world(|w| {
            // Every line in sight asks for this, again and again.
            w.until = Instant::now() + LIMIT_CUSTOM;
            w.read(&Value::Integer(at as i64), size)
        })?;
        let Some(bytes) = bytes else { return Some("??".into()) };
        // The original gives the bytes one by one, and then the address.
        let mut given: MultiValue = bytes.into_iter().map(|b| Value::Integer(b as i64)).collect();
        given.push_back(Value::Integer(at as i64));
        let shown = show.call::<Value>(given);
        if self.world(|w| w.on_time().is_err()) == Some(true) {
            // It would hold up the window every time.
            let _ = custom.raw_set("show", Value::Nil);
        }
        Some(match shown {
            Ok(Value::String(text)) => String::from_utf8_lossy(&text.as_bytes()).into_owned(),
            Ok(Value::Integer(n)) => n.to_string(),
            Ok(Value::Number(n)) => n.to_string(),
            _ => "??".into(),
        })
    }

    /// Work on what the script sees. Only while no Lua runs.
    pub fn world<R>(&self, work: impl FnOnce(&mut World) -> R) -> Option<R> {
        self.lua.app_data_mut::<World>().map(|mut w| work(&mut w))
    }
}

impl TableScript {
    /// `has_source`: for the table's own script, which is run later.
    fn new(has_source: bool, world: World) -> mlua::Result<Self> {
        let state = State::new(world)?;
        state.world(|w| w.until = Instant::now() + LIMIT);
        Ok(TableScript {
            state: Some(state),
            home: None,
            later: Vec::new(),
            names: HashMap::new(),
            remarks: HashMap::new(),
            changes: 0,
            has_source,
            seen: None,
            pid: None,
            shown: Default::default(),
        })
    }

    /// What it named while Lua is still away.
    pub fn hear(&mut self, named: Named) -> bool {
        let is_new = self.changes != named.changes;
        (self.names, self.remarks, self.changes) = (named.names, named.remarks, named.changes);
        is_new
    }

    pub fn name(&self, name: &str) -> Option<u64> {
        self.names.get(name).copied()
    }

    pub fn remarks(&self) -> HashMap<u64, Remark> {
        self.remarks.clone()
    }

    /// Takes over what the script named since the last time. False when that is nothing.
    fn publish(&mut self) -> bool {
        let now = self.state.as_ref().and_then(|s| {
            let seen = self.changes;
            s.world(|w| (w.changes != seen).then(|| (w.names.clone(), w.remarks.clone(), w.changes)))?
        });
        let Some((names, remarks, changes)) = now else { return false };
        (self.names, self.remarks, self.changes) = (names, remarks, changes);
        true
    }

    /// Changes what the script named: now, or as soon as Lua is back.
    pub fn change(&mut self, work: impl FnOnce(&mut World) + Send + 'static) {
        self.later.push(Box::new(work));
        self.catch_up();
    }

    /// None while Lua is away.
    pub fn look<R>(&self, work: impl FnOnce(&World) -> R) -> Option<R> {
        self.state.as_ref()?.world(|w| work(w))
    }

    /// True when it named something else meanwhile.
    fn catch_up(&mut self) -> bool {
        let Some(state) = &self.state else { return false };
        for work in std::mem::take(&mut self.later) {
            state.world(work);
        }
        self.publish()
    }

    /// The user's own words count more than the script's.
    pub fn forget_remark(&mut self, at: u64) {
        self.remarks.remove(&at);
        self.change(move |w| {
            w.remarks.remove(&at);
            w.changes += 1;
        });
    }

    /// What a block did besides its text, once its script is on or off. False when that is nothing.
    pub fn take_over(&mut self, work: &mut Work) -> bool {
        let gone: Vec<String> = work.names.iter().filter(|n| n.1.is_none()).map(|n| n.0.clone()).collect();
        let remarks = std::mem::take(&mut work.remarks);
        if gone.is_empty() && remarks.is_empty() {
            return false;
        }
        self.change(move |w| {
            for name in gone {
                w.changes += u64::from(w.names.remove(&name).is_some());
            }
            for (at, is_header, text) in remarks {
                w.remark(at, is_header, text);
            }
        });
        true
    }
}

impl Session {
    /// The value at a place as a type of the table's script shows it. None when there is no such type. While Lua is in
    /// use it is the one from before, if there is one.
    pub fn custom_value(&self, name: &str, at: u64) -> Option<String> {
        let script = self.table_script.as_ref()?;
        // Until the script has seen this game it would read the one before.
        if script.pid != Some(self.process.as_ref()?.pid) {
            return None;
        }
        let mut shown = script.shown.borrow_mut();
        let Some(state) = &script.state else { return shown.get(&(name.to_string(), at)).cloned() };
        let text = state.custom(name, at)?;
        if shown.len() > 10_000 {
            shown.clear();
        }
        shown.insert((name.to_string(), at), text.clone());
        Some(text)
    }

    /// Asks whether the table's script may run, or goes by the setting.
    pub(crate) fn start_table_script(&mut self) {
        let old = self.end_table_run();
        self.table_script = None;
        if self.has_timers(old) {
            self.warn("Lua starts over, which ended the timers of cheats that are on. Turn those off and on again");
        }
        self.end_all_timers();
        self.names_revision += 1;
        self.table_lua = (self.table.revision(), self.table.lua_script());
        let Some(source) = self.table_lua.1.clone() else { return };
        self.start_lua(true);
        let code: Arc<str> = code_of(&block_of(&source)).into();
        let mut attempt = Attempt::new("Table script".into(), &code, Section::Enable, Traces::default());
        attempt.timer = Some(TABLE_MAIN);
        let first = source.len() - source.trim_start_matches('\n').len();
        let (number, mine) = (attempt.number, code.clone());
        let writes = self.table_script.as_ref().and_then(|s| s.state.as_ref()).map(|state| {
            state.world(|w| {
                w.table_number = number;
                w.chunks.insert(TABLE_CHUNK.into(), (String::new(), mine));
                w.lines.insert(TABLE_CHUNK.into(), 1 + first);
            });
            let mut writes = writers(state, &code);
            writes.extend(changes_in(&code));
            writes.dedup();
            writes
        });
        let Some(writes) = writes else { return };
        let (leave, assembled) = (Leave::None, Assembled::default());
        self.table_run = Some(TableRun { number, code: code.clone(), leave, is_next: false, assembled });
        let parts = vec![Part { kind: PartKind::Table, name: String::new(), code: code.clone() }];
        let asked = Asked { parts, code: Arc::new([code].into()), writes, extra: Vec::new() };
        self.ask_for_table(attempt, asked);
    }

    /// Before its script runs, or when that got to code that was not shown.
    pub(crate) fn ask_for_table(&mut self, mut attempt: Attempt, asked: Asked) {
        if self.ask(&mut attempt, asked).is_err() {
            self.end_table_run();
            self.end_timers(attempt.number);
            let text = "The table's Lua script does not run, by your settings. \"Lua in scripts\" there changes that";
            return self.say(text, false);
        }
        if let Some(question) = &mut attempt.question {
            question.name = THIS_TABLE.into();
            return self.wait_for_answer(attempt);
        }
        self.allow_table(attempt.timer == Some(TABLE_MAIN), attempt.leave.clone());
    }

    /// `runs`: from its start, else only its timers go on.
    pub(crate) fn allow_table(&mut self, runs: bool, leave: Leave) {
        let Some(run) = &mut self.table_run else { return };
        run.is_next |= runs;
        let number = run.number;
        self.allow(number, leave);
        self.run_table_script();
    }

    /// The number that its timers had. What it had assembled is put back, as nobody could turn that off any more.
    pub(crate) fn end_table_run(&mut self) -> Option<u64> {
        let run = self.table_run.take()?;
        self.put_back_table(run.assembled);
        Some(run.number)
    }

    /// Before the game goes as well.
    pub(crate) fn put_back_table(&mut self, mut assembled: Assembled) {
        let Some(process) = self.process.clone().filter(|p| p.is_alive()) else { return };
        if let Err(e) = assembled.put_back(&process) {
            self.warn(format!("The table's Lua script: {e}. Restarting the game gets rid of it"));
        }
    }

    /// Whether a changed script of the table is still to start: not while scripts are on, as what they keep in Lua,
    /// which turning them off may need, would be gone.
    pub fn table_lua_waits(&self) -> bool {
        (!self.scripts.is_empty() || !self.turns.is_empty()) && self.table.lua_script() != self.table_lua.1
    }

    /// Starts the script over when its text was changed, also by Undo.
    fn follow_table_lua(&mut self) {
        if self.table_lua.0 == self.table.revision() {
            return;
        }
        if self.table.lua_script() == self.table_lua.1 {
            self.table_lua.0 = self.table.revision();
        } else if !self.table_lua_waits() {
            self.start_table_script();
        }
    }

    fn start_lua(&mut self, has_source: bool) {
        match TableScript::new(has_source, World::new()) {
            Ok(script) => self.table_script = Some(script),
            Err(e) => self.warn(format!("Lua cannot run: {e}")),
        }
    }

    fn show_table(&mut self, world: &mut World) {
        world.xml = self.table.to_xml();
        world.records = Some(self.records());
        let t = &self.table;
        world.structures = t.structures().into_iter().map(|(node, name)| (name, t.fields(node))).collect();
    }

    /// Shows the script the table and the game as they are now.
    fn show_all(&mut self, script: &mut TableScript, state: &State) -> mlua::Result<()> {
        self.refresh_symbols();
        let pid = self.process.as_ref().map(|p| p.pid);
        let is_other = std::mem::replace(&mut script.pid, pid) != pid;
        if is_other {
            state.lua.globals().set("monopipe", Value::Nil)?;
        }
        let seen = Some((self.table.revision(), self.process_revision));
        let is_new = std::mem::replace(&mut script.seen, seen) != seen;
        let has_records =
            |w: &mut World| w.records.as_ref().is_some_and(|r| !r.is_changed() && r.base == self.table.revision());
        let records = (!state.world(has_records).unwrap_or(false)).then(|| self.records());
        state.world(|world| {
            if records.is_some() {
                world.records = records;
            }
            if let Some(records) = &mut world.records {
                (records.active, records.busy) = (self.active_entries(), self.busy_entries());
            }
            if is_new {
                world.symbols = self.symbols.clone();
                if script.has_source {
                    self.show_table(world);
                }
                world.modules = self.modules.clone();
                world.process = self.process.clone();
            }
            if is_other {
                script.shown.borrow_mut().clear();
                // Places in a game that is gone mean nothing in the next one.
                world.end_cheat_timers();
                // No need to wait: they look for the places in this one.
                world.timers.values_mut().for_each(Timer::hurry);
                world.forget_mono();
                world.names.clear();
                world.remarks.clear();
                world.changes += 1;
            }
            world.registered.clone_from(&self.registered);
            world.metadata.clone_from(&self.metadata.found);
            self.show_mono(&mut world.mono);
            world.writing.memory = self.consent.memory.clone();
            world.writing.running = self.consent.running.clone();
            world.until = Instant::now() + LIMIT;
        });
        state.lua.globals().set("process", self.process.as_ref().map(|p| p.name.clone()))
    }

    /// Takes Lua back once the block that used it has ended. False while it is away.
    pub(crate) fn lua_is_home(&mut self) -> bool {
        let Some(script) = &mut self.table_script else { return true };
        if script.state.is_some() {
            return true;
        }
        match script.home.as_ref().map(|home| home.try_recv()) {
            Some(Ok(state)) => {
                script.state = Some(state);
                script.home = None;
                self.names_revision += u64::from(script.catch_up());
            }
            Some(Err(TryRecvError::Empty)) => return false,
            Some(Err(TryRecvError::Disconnected)) | None => {
                self.warn("Lua stopped unexpectedly, so the table's script starts over");
                self.start_table_script();
            }
        }
        true
    }

    /// Lua for a block. It has to come back through `home`.
    pub(crate) fn lend_lua(&mut self, home: Receiver<State>) -> Result<State, String> {
        if self.table_script.is_none() {
            self.start_lua(false);
        }
        let mut script = self.table_script.take().ok_or("Lua cannot run")?;
        let state = script.state.take().ok_or("Lua is in use")?;
        let shown = self.show_all(&mut script, &state);
        script.home = Some(home);
        self.table_script = Some(script);
        shown.map_err(|e| e.to_string())?;
        Ok(state)
    }

    /// Starts the script over when it was changed, and shows it another game.
    pub(crate) fn tick_table_script(&mut self) {
        // One that goes on and on has to make place for what the user made of it.
        if !self.lua_is_home() && !self.is_table_running() {
            return;
        }
        self.follow_table_lua();
        let pid = self.process.as_ref().map(|p| p.pid);
        let Some(mut script) = self.table_script.take() else { return };
        if script.pid != pid
            && let Some(state) = script.state.take()
        {
            if let Err(e) = self.show_all(&mut script, &state) {
                self.warn(format!("Lua cannot see the game: {e}"));
            }
            script.state = Some(state);
            self.names_revision += u64::from(script.publish());
        }
        self.table_script = Some(script);
    }
}
