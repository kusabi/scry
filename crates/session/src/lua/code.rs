//! Lua in a cheat that runs code in the game: `autoAssemble` and `executeCode`.
//!
//! What `autoAssemble` did to the game's code is kept for its cheat ([`Assembled`]), as nothing else could turn it off:
//! the table may never look at what the function returns, or fail halfway. What is left of it when the cheat has been
//! turned off is put back.
//!
//! A function of the game that does not return in time goes on in the game, as nobody can stop it safely. Until it
//! ends, no memory that it may use is given back ([`Running`]).

use crate::lua::records::refuse;
use crate::lua::table_script::World;
use crate::lua::write::{Shared, change};
use mlua::{IntoLua, Lua, LuaString, MultiValue, Table, Value};
use scry_core::Memory;
use scry_core::call::{Arg, Call};
use scry_core::process::Process;
use scry_core::scan::Progress;
use scry_core::script::{Env, Found, Mistake, Outcome, Ran, Section, Traces, read, run_part, search};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a function of the game may take when the Lua does not say. The original waits for ever.
const LONGEST_CALL: Duration = Duration::from_secs(10);
const MOST_ARGS: usize = 64;

/// Functions of the game that had not returned in time.
#[derive(Default)]
pub(crate) struct Running {
    calls: Vec<Call>,
    /// Memory that the Lua is done with, but those may not be.
    gone: Vec<u64>,
}

impl Running {
    pub fn look(&mut self, process: &Process) {
        self.calls.retain(|call| !call.is_done());
        if self.calls.is_empty() {
            self.gone.drain(..).for_each(|at| _ = process.free(at));
        }
    }

    /// Gives memory back, now or once nobody can use it any more.
    pub fn free(&mut self, process: &Process, places: &[u64]) {
        self.gone.extend(places);
        self.look(process);
    }
}

pub(crate) type SharedRunning = Arc<Mutex<Running>>;

/// New memory, with the names in it that are still in use.
type Blocks = Vec<(u64, Vec<String>)>;

/// What the `autoAssemble` of one cheat did to the game, as far as it is still there.
#[derive(Clone, Default)]
pub(crate) struct Assembled {
    /// Address, bytes before the cheat, and bytes now. None overlap.
    patches: Vec<(u64, Vec<u8>, Vec<u8>)>,
    blocks: Blocks,
}

impl Assembled {
    /// Whoever writes the old bytes back this way has turned it off.
    fn wrote(&mut self, at: u64, old: &[u8], new: &[u8]) {
        let mut rest = vec![(at, old, new)];
        for (from, _, now) in &mut self.patches {
            let to = *from + now.len() as u64;
            let mut left = Vec::new();
            for (at, old, new) in rest {
                let end = at + new.len() as u64;
                let (first, last) = (at.max(*from), end.min(to));
                if first >= last {
                    left.push((at, old, new));
                    continue;
                }
                let [a, b] = [first, last].map(|place| (place - at) as usize);
                now[(first - *from) as usize..(last - *from) as usize].copy_from_slice(&new[a..b]);
                if a > 0 {
                    left.push((at, &old[..a], &new[..a]));
                }
                if last < end {
                    left.push((last, &old[b..], &new[b..]));
                }
            }
            rest = left;
        }
        self.patches.extend(rest.into_iter().map(|(at, old, new)| (at, old.to_vec(), new.to_vec())));
        self.patches.retain(|(_, old, new)| old != new);
    }

    /// Puts back what is still as it was written. Returns the places that something else has changed since. New memory
    /// stays, as the game may be in it.
    pub fn put_back(&mut self, process: &Process) -> Result<Vec<u64>, String> {
        let mut left = Vec::new();
        for (at, old, new) in self.patches.iter().rev() {
            let now = process.read_vec(*at, new.len());
            if now.as_ref() == Some(new) {
                process.write(*at, old).map_err(|e| format!("cannot put back its code at {at:X}: {e}"))?;
            } else if now.is_some_and(|now| now != *old) {
                left.push(*at);
            }
        }
        self.patches.clear();
        Ok(left)
    }

    /// Leaves out what was there before.
    pub fn forget(&mut self, before: &Assembled) {
        self.patches.retain(|patch| !before.patches.contains(patch));
    }

    /// Takes over what a script did. `memory`: all that scripts made.
    pub fn add(&mut self, process: &Process, outcome: &Outcome, kept: Vec<(u64, Vec<String>)>, memory: &HashSet<u64>) {
        self.blocks = kept;
        self.blocks.extend(outcome.traces.blocks().iter().cloned());
        for (at, old, new) in &outcome.writes {
            let Some((is_data, start)) = process.kind_of(*at) else { continue };
            // Where scripts keep their own values. The game only gets there by what is put back.
            if memory.contains(&start) || self.has(start) {
                continue;
            }
            // A value of the game stays as it was set, just as it does when Auto Assembler text sets it. Not code,
            // nor what leads into our memory.
            if !is_data || self.leads_to_ours(process, new) {
                self.wrote(*at, old, new);
            }
        }
    }

    fn leads_to_ours(&self, process: &Process, bytes: &[u8]) -> bool {
        let mut pointers = bytes.windows(process.pointer_size()).map(|bytes| {
            let mut whole = [0; 8];
            whole[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(whole)
        });
        pointers.any(|to| {
            let start = process.kind_of(to).map(|kind| kind.1);
            start.is_some_and(|start| self.has(start))
        })
    }

    /// Those that a script may give back: the memory in what `autoAssemble` returned back then, or the latest by each
    /// name. The others come second.
    fn known(&self, only: Option<&[u64]>) -> (Blocks, Blocks) {
        let is_known = |at: usize| {
            let (start, names) = &self.blocks[at];
            match only {
                Some(places) => {
                    places.iter().any(|p| p >= start && p - start < 1 << 30 && self.nearest(*p) == Some(*start))
                }
                None => names.iter().all(|name| !self.blocks[at + 1..].iter().any(|later| later.1.contains(name))),
            }
        };
        let (known, others): (Vec<_>, Vec<_>) = (0..self.blocks.len()).partition(|at| is_known(*at));
        let of = |which: Vec<usize>| which.into_iter().map(|at| self.blocks[at].clone()).collect();
        (of(known), of(others))
    }

    pub fn has(&self, start: u64) -> bool {
        self.blocks.iter().any(|b| b.0 == start)
    }

    fn nearest(&self, place: u64) -> Option<u64> {
        self.blocks.iter().map(|b| b.0).filter(|start| *start <= place).max()
    }
}

/// Lets something run that looks at a progress of its own, and is cancelled with the Lua. The time does not count.
fn aside<R: Send>(lua: &Lua, work: impl FnOnce(&Progress) -> R + Send) -> mlua::Result<R> {
    let progress = change(lua, |w| {
        w.on_time()?;
        Ok(w.progress.clone())
    })?;
    let (start, own) = (Instant::now(), Progress::default());
    let done = std::thread::scope(|threads| {
        let work = threads.spawn(|| work(&own));
        while !work.is_finished() {
            if progress.cancel.load(Relaxed) {
                own.cancel.store(true, Relaxed);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        work.join()
    });
    change(lua, |w| {
        w.until += start.elapsed();
        w.on_time()
    })?;
    done.map_err(|_| mlua::Error::runtime("it stopped unexpectedly"))
}

/// Runs one part of a script. Nothing has happened when that fails.
fn run(
    lua: &Lua,
    text: &str,
    section: Section,
    before: &Traces,
    check: bool,
) -> mlua::Result<Result<Outcome, Mistake>> {
    let script = match read(text, section) {
        Ok(draft) if !draft.blocks().is_empty() => {
            let line = Some(draft.blocks()[0].line);
            return Ok(Err(Mistake { line, text: "Lua inside of what autoAssemble gets cannot run yet".into() }));
        }
        Ok(draft) => draft.fill(&[]),
        Err(e) => Err(e),
    };
    let script = match script {
        Ok(script) => script,
        Err(e) => return Ok(Err(e)),
    };
    let mut found = Found::new();
    loop {
        let start = Instant::now();
        let (ran, process) = {
            let w = lua.app_data_ref::<World>().ok_or_else(|| mlua::Error::runtime("not ready"))?;
            w.on_time().map_err(mlua::Error::runtime)?;
            let Some(process) = w.process.clone() else { return Ok(Err("attach to a game first".into())) };
            let lookup = |name: &str| w.name(name);
            let no_address = |name: &str| w.metadata.as_ref()?.find(&*process, name)?.err();
            let env = Env { process: &process, modules: &w.modules, lookup: &lookup, no_address: &no_address };
            (run_part(&env, &script, section, before, &found, check), process)
        };
        // It may have waited for a thread.
        change(lua, |w| {
            w.until += start.elapsed();
            if script.starts_threads()
                && let Some(journal) = &mut w.writing.journal
            {
                journal.has_threads = true;
            }
            Ok(())
        })?;
        match ran {
            Ok(Ran::Done(outcome)) => return Ok(Ok(outcome)),
            Ok(Ran::Search(searches)) => match aside(lua, |progress| search(&process, &searches, progress))? {
                Ok(more) => found.extend(more),
                Err(e) => return Ok(Err(script.explain(e))),
            },
            Err(e) => return Ok(Err(e)),
        }
    }
}

/// True, and what it takes to turn it off again; or false, and why.
fn auto_assemble(lua: &Lua, (text, second, third): (LuaString, Value, Value)) -> mlua::Result<MultiValue> {
    change(lua, |w| w.may_write("autoAssemble"))?;
    if matches!(second, Value::Boolean(true)) {
        return refuse(lua, "autoAssemble into the program that runs the table".into());
    }
    let info =
        [second, third].into_iter().find_map(|value| if let Value::Table(info) = value { Some(info) } else { None });
    let section = if info.is_some() { Section::Disable } else { Section::Enable };
    let (names, places) = match &info {
        Some(info) => known_from(info)?,
        None => Default::default(),
    };
    let (check, (blocks, others)) = change(lua, |w| {
        let check = w.block.as_ref().is_none_or(|b| b.is_check);
        let blocks = w.writing.journal.as_ref().map(|j| j.assembled.known(info.is_some().then_some(&places[..])));
        Ok((check, blocks.unwrap_or_default()))
    })?;
    let outcome = match run(lua, &text.to_string_lossy(), section, &Traces::of(names, blocks), check)? {
        Ok(outcome) => outcome,
        Err(e) => return (false, e.to_string()).into_lua_multi_of(lua),
    };
    change(lua, |w| {
        if let Some(block) = &mut w.block {
            block.names.extend(outcome.unregistered.iter().map(|name| (name.clone(), None)));
            block.names.extend(outcome.registered.iter().map(|(name, at)| (name.clone(), Some(*at))));
            if check {
                block.pretend.written += outcome.written;
                block.pretend.made.extend(outcome.allocs.iter().map(|a| (a.1, a.1 + a.2 as u64)));
            }
        }
        match &mut w.writing.journal {
            Some(journal) if !check => journal.assemble(&outcome, others),
            _ => Ok(()),
        }
    })?;
    if info.is_some() {
        return Ok(MultiValue::from_vec(vec![Value::Boolean(true)]));
    }
    Ok(MultiValue::from_vec(vec![Value::Boolean(true), Value::Table(info_of(lua, &outcome)?)]))
}

/// A small help for what returns two different things.
trait Both {
    fn into_lua_multi_of(self, lua: &Lua) -> mlua::Result<MultiValue>;
}

impl<A: IntoLua, B: IntoLua> Both for (A, B) {
    fn into_lua_multi_of(self, lua: &Lua) -> mlua::Result<MultiValue> {
        Ok(MultiValue::from_vec(vec![self.0.into_lua(lua)?, self.1.into_lua(lua)?]))
    }
}

/// In the form that the original gives it.
fn info_of(lua: &Lua, outcome: &Outcome) -> mlua::Result<Table> {
    let (info, allocs, symbols) = (lua.create_table()?, lua.create_table()?, lua.create_table()?);
    for (name, at, size) in &outcome.allocs {
        let alloc = lua.create_table()?;
        alloc.set("address", *at as i64)?;
        alloc.set("size", *size)?;
        allocs.set(name.as_str(), alloc)?;
    }
    for (name, at) in outcome.traces.names() {
        symbols.set(name.as_str(), *at as i64)?;
    }
    info.set("allocs", allocs)?;
    info.set("symbols", symbols)?;
    info.set("registeredsymbols", outcome.registered.iter().map(|r| r.0.clone()).collect::<Vec<_>>())?;
    info.set("exceptionlist", lua.create_table()?)?;
    Ok(info)
}

/// The names in it, and where its memory is. It is only a table: anything may stand there.
fn known_from(info: &Table) -> mlua::Result<(HashMap<String, u64>, Vec<u64>)> {
    let (mut names, mut places) = (HashMap::new(), Vec::new());
    if let Value::Table(symbols) = info.raw_get("symbols")? {
        for pair in symbols.pairs::<Value, Value>() {
            if let (Value::String(name), Value::Integer(at)) = pair? {
                names.insert(name.to_string_lossy().to_lowercase(), at as u64);
            }
        }
    }
    if let Value::Table(allocs) = info.raw_get("allocs")? {
        for pair in allocs.pairs::<Value, Value>() {
            if let (Value::String(name), Value::Table(alloc)) = pair?
                && let Value::Integer(at) = alloc.raw_get("address")?
            {
                names.insert(name.to_string_lossy().to_lowercase(), at as u64);
                places.push(at as u64);
            }
        }
    }
    Ok((names, places))
}

fn assemble_check(lua: &Lua, (text, enable, _): (LuaString, Option<bool>, Value)) -> mlua::Result<MultiValue> {
    // Its searches could hold up the window for long.
    change(lua, |w| w.block.is_some().then_some(()).ok_or("autoAssembleCheck cannot be used here".to_string()))?;
    let section = if enable.unwrap_or(true) { Section::Enable } else { Section::Disable };
    match run(lua, &text.to_string_lossy(), section, &Traces::default(), true)? {
        Ok(_) => Ok(MultiValue::from_vec(vec![Value::Boolean(true)])),
        Err(e) => (false, e.to_string()).into_lua_multi_of(lua),
    }
}

/// Runs a function of the game: its result, or nothing and why.
fn call(lua: &Lua, name: &str, address: &Value, args: &[Arg], limit: Option<Duration>) -> mlua::Result<MultiValue> {
    let fail = |why: &str| (Value::Nil, why).into_lua_multi_of(lua);
    let started = change(lua, |w| {
        w.may_write(name)?;
        let shown = if let Value::String(text) = address { text.to_string_lossy() } else { "this address".into() };
        let at = w.place(address).ok_or_else(|| format!("{name}: {shown} is not known"))?;
        if w.block.as_ref().is_some_and(|b| b.is_check) {
            return Ok(None);
        }
        let process = w.process.clone().ok_or("attach to a game first")?;
        w.writing.running.lock().unwrap_or_else(PoisonError::into_inner).look(&process);
        if let Some(journal) = &mut w.writing.journal {
            journal.has_threads = true;
        }
        let call = Call::start(&process, at, args).map_err(|e| format!("{name}: {e}"));
        Ok(Some((call, at, process)))
    })?;
    let Some((call, at, process)) = started else { return Ok(MultiValue::from_vec(vec![Value::Integer(0)])) };
    let call = match call {
        Ok(call) => call,
        Err(e) => return fail(&e),
    };
    let ended = wait(lua, limit.unwrap_or(LONGEST_CALL), |time| call.wait(time));
    if !matches!(ended, Ok(true)) {
        change(lua, |w| {
            w.writing.running.lock().unwrap_or_else(PoisonError::into_inner).calls.push(call);
            Ok(())
        })?;
        return match (ended?, limit) {
            (_, Some(_)) => fail("Execution timeout"),
            _ => Err(mlua::Error::runtime(format!(
                "the code at {at:X} has not returned after {} seconds. It may still run in the game",
                LONGEST_CALL.as_secs()
            ))),
        };
    }
    if !process.is_alive() {
        return Err(mlua::Error::runtime("the game has ended"));
    }
    match call.result() {
        Some(result) => Ok(MultiValue::from_vec(vec![Value::Integer(result as i64)])),
        None => fail("it ended its thread instead of returning"),
    }
}

/// Waits until something is so, or for this long, with an end when the Lua is cancelled. That does not count as time
/// that the Lua takes, but only so much of it is allowed.
pub(crate) fn wait(lua: &Lua, time: Duration, is_so: impl Fn(Duration) -> bool) -> mlua::Result<bool> {
    let (progress, left) = change(lua, |w| {
        w.on_time()?;
        Ok((w.progress.clone(), w.writing.may_wait))
    })?;
    let start = Instant::now();
    let is_so = loop {
        let rest = time.min(left).saturating_sub(start.elapsed());
        // A cancelled one is noticed below.
        if is_so(rest.min(Duration::from_millis(10))) {
            break true;
        }
        if rest.is_zero() || progress.cancel.load(Relaxed) {
            break false;
        }
    };
    change(lua, |w| {
        let took = start.elapsed();
        w.until += took;
        w.writing.may_wait = left.saturating_sub(took);
        w.on_time()?;
        match !is_so && time > left {
            true => Err(format!("it waits too long: more than {} seconds in all", w.writing.most_wait.as_secs())),
            false => Ok(is_so),
        }
    })
}

/// `executeCode(address, value, timeout)`: a function that takes one value.
fn execute_code(lua: &Lua, (address, value, limit): (Value, Value, Option<i64>)) -> mlua::Result<MultiValue> {
    const NAME: &str = "executeCode";
    change(lua, |w| w.may_write(NAME))?;
    // As tables expect.
    if address.is_nil() {
        return Ok(MultiValue::new());
    }
    let value = change(lua, |w| match &value {
        Value::Nil => Ok(0),
        value => w.place(value).ok_or_else(|| format!("{NAME}: its value is neither a number nor a known address")),
    })?;
    // -1 is for ever there.
    let limit = limit.and_then(|ms| u64::try_from(ms).ok()).map(Duration::from_millis);
    call(lua, NAME, &address, &[Arg::Number(value)], limit)
}

/// `executeCodeEx(kind, timeout, address, ...)`: any number of values, each by itself or as `{type=, value=}`.
fn execute_code_ex(lua: &Lua, mut given: MultiValue) -> mlua::Result<MultiValue> {
    const NAME: &str = "executeCodeEx";
    change(lua, |w| w.may_write(NAME))?;
    let fail = |why: &str| (Value::Nil, why).into_lua_multi_of(lua);
    if given.len() < 3 {
        return fail("Not enough parameters. Minimum: callmethod, timeout, address");
    }
    // Ours works for both kinds of function.
    let kind = given.pop_front().unwrap_or(Value::Nil);
    if lua.coerce_integer(kind)?.unwrap_or(0) >= 2 {
        return fail("Invalid callmethod");
    }
    let limit = lua.coerce_integer(given.pop_front().unwrap_or(Value::Nil))?;
    let limit = limit.and_then(|ms| u64::try_from(ms).ok()).map(Duration::from_millis);
    let address = given.pop_front().unwrap_or(Value::Nil);
    if given.len() > MOST_ARGS {
        return Err(mlua::Error::runtime(format!("{NAME}: too many values")));
    }
    let mut args = Vec::new();
    for (i, value) in given.into_iter().enumerate() {
        match arg(lua, value)? {
            Some(arg) => args.push(arg),
            None => return fail(&format!("No idea how to handle the type you provided for parameter {}", i + 4)),
        }
    }
    call(lua, NAME, &address, &args, limit)
}

fn arg(lua: &Lua, value: Value) -> mlua::Result<Option<Arg>> {
    let (kind, value) = match value {
        Value::Table(table) => {
            let of = |name: &str, at: i64| match table.get::<Value>(name)? {
                Value::Nil => table.get::<Value>(at),
                value => Ok(value),
            };
            (lua.coerce_integer(of("type", 1)?)?, of("value", 2)?)
        }
        Value::String(_) => (Some(3), value),
        Value::Integer(_) => (Some(0), value),
        Value::Number(_) => (Some(1), value),
        _ => (None, value),
    };
    let text = |value| lua.coerce_string(value);
    Ok(match kind {
        Some(0) => lua.coerce_integer(value)?.map(|n| Arg::Number(n as u64)),
        Some(1) => lua.coerce_number(value)?.map(|n| Arg::Float(n as f32)),
        Some(2) => lua.coerce_number(value)?.map(Arg::Double),
        Some(3) => text(value)?.map(|text| Arg::Bytes([&text.as_bytes()[..], &[0]].concat())),
        Some(4) => text(value)?.map(|text| {
            let units = text.to_string_lossy();
            Arg::Bytes(units.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
        }),
        _ => None,
    })
}

pub(crate) fn setup(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    globals.set("autoAssemble", lua.create_function(auto_assemble)?)?;
    globals.set("autoAssembleCheck", lua.create_function(assemble_check)?)?;
    globals.set("executeCode", lua.create_function(execute_code)?)?;
    globals.set("executeCodeEx", lua.create_function(execute_code_ex)?)
}

/// All that scripts made, for [`Assembled::add`].
pub(crate) fn known_memory(memory: &Shared<u64>, own: &[(u64, u64)]) -> HashSet<u64> {
    let all = memory.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().copied().chain(own.iter().map(|m| m.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_puts_the_old_bytes_back_leaves_nothing_to_undo() {
        let mut all = Assembled::default();
        all.wrote(100, &[1, 2, 3, 4], &[9, 9, 9, 9]);
        all.wrote(104, &[5, 6], &[8, 8]);
        assert_eq!(all.patches.len(), 2);
        // Both at once, and a byte more on each side.
        all.wrote(99, &[7, 9, 9, 9, 9, 8, 8, 7], &[7, 1, 2, 3, 4, 5, 6, 7]);
        assert!(all.patches.is_empty());
        // A part of it, twice: what was there first counts.
        all.wrote(100, &[1, 2, 3, 4], &[9, 9, 9, 9]);
        all.wrote(102, &[9, 9, 5], &[7, 7, 7]);
        assert_eq!(all.patches, [(100, vec![1, 2, 3, 4], vec![9, 9, 7, 7]), (104, vec![5], vec![7])]);
    }

    #[test]
    fn memory_is_known_by_its_latest_name() {
        let block = |at, name: &str| (at, vec![name.to_string()]);
        let all = Assembled { patches: Vec::new(), blocks: vec![block(16, "a"), block(32, "b"), block(48, "a")] };
        assert_eq!(all.known(None), (vec![block(32, "b"), block(48, "a")], vec![block(16, "a")]));
        assert_eq!(all.known(Some(&[17])).0, [block(16, "a")]);
    }
}
