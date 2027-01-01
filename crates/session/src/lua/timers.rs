//! `createTimer`: Lua of a cheat that goes on after the cheat is on.
//!
//! A timer belongs to the cheat that was being turned on, or was on, when it was made. It runs while that one is on:
//! turning it off, deleting it, another table and another game all end it, and the user can stop it by itself. So
//! nothing goes on that nobody sees, which the original does not care about.
//!
//! Those of the table's own script (`TableRun`) run the same way for as long as the table is open, also without a game,
//! and so does that script itself: as [`TABLE_MAIN`], once.
//!
//! Lua can only be used by one, so timers take turns with the Lua of cheats, which goes first. The one that has waited
//! longest is next, and none waits twice: what it missed is left out. Each time it runs on a thread of its own, just as
//! a block does (`lua/block.rs`), with the same leave: the user's yes to exactly this code. Other code is asked about.
//!
//! What it writes stays when it fails, as the rest of the cheat's Lua counts on what was written. What it changes in the
//! table is one step to undo for as long as nobody else changes the table.

use crate::lua::block::{Ended, Job, Work};
use crate::lua::code::wait;
use crate::lua::consent::Leave;
use crate::lua::records::{is_true, method, refuse, text, whole};
use crate::lua::table_script::{State, TABLE_CHUNK, World, plain};
use crate::lua::turns::Before;
use crate::lua::write::change;
use crate::script::{Attempt, Turn};
use crate::{LuaRule, Session};
use mlua::{AnyUserData, Function, IntoLua, Lua, MetaMethod, MultiValue, UserData, UserDataMethods, Value};
use scry_core::script::{Section, Traces};
use scry_table::NodeId;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How long one run may take, without what it waits.
pub(crate) const LIMIT: Duration = Duration::from_secs(2);
/// How long one run may wait in all: other Lua waits too.
pub(crate) const MOST_WAIT: Duration = Duration::from_secs(10);
/// As in Windows, whatever the Lua asks for.
const LEAST: u64 = 10;
/// Of one cheat at once.
const MOST: usize = 100;
/// Different texts that the timers of one cheat may say.
const MOST_TOLD: usize = 50;
/// Whoever turns a cheat off waits this long for a timer, and then ends it.
const PATIENCE: Duration = Duration::from_secs(1);

/// Not a timer: the table's own script, from its start.
pub(crate) const TABLE_MAIN: u64 = 0;
/// Of one run of a timer of the table's script, which often looks through a lot.
pub(crate) const TABLE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(crate) struct Timer {
    /// See `On::number`. 0: of a check, where none runs.
    owner: u64,
    interval: u64,
    enabled: bool,
    run: Option<Function>,
    is_once: bool,
    due: Instant,
    born: Instant,
}

impl Timer {
    fn is_running(&self) -> bool {
        self.enabled && self.interval > 0 && self.run.is_some()
    }

    pub fn is_of(&self, owner: u64) -> bool {
        self.owner == owner
    }

    pub fn hurry(&mut self) {
        self.due = Instant::now();
    }

    fn wait(&self) -> Duration {
        Duration::from_millis(self.interval.max(LEAST))
    }
}

/// What Lua holds for one.
struct Handle(u64);

impl UserData for Handle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, this, key: Value| get(lua, this.0, &text(lua, key)?));
        methods.add_meta_method(MetaMethod::NewIndex, |lua, this, (key, value): (Value, Value)| {
            set(lua, this.0, &text(lua, key)?, value)
        });
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<Handle>().is_ok_and(|other| other.0 == this.0))
        });
    }
}

fn get(lua: &Lua, id: u64, name: &str) -> mlua::Result<Value> {
    let timer = change(lua, |w| Ok(w.timers.get(&id).cloned()))?;
    let is = name.to_lowercase();
    let again =
        |name: &'static str| method::<Handle>(lua, move |lua, _| Ok(MultiValue::from_vec(vec![get(lua, id, name)?])));
    let set_to = |name: &'static str| {
        method::<Handle>(lua, move |lua, args| {
            set(lua, id, name, args.back().cloned().unwrap_or(Value::Nil))?;
            Ok(MultiValue::new())
        })
    };
    match &*is {
        // One that is gone does nothing any more.
        "enabled" => timer.is_some_and(|t| t.enabled).into_lua(lua),
        "interval" => timer.map_or(0, |t| t.interval).into_lua(lua),
        "ontimer" => timer.and_then(|t| t.run).into_lua(lua),
        "getenabled" => again("Enabled"),
        "getinterval" => again("Interval"),
        "getontimer" => again("OnTimer"),
        "setenabled" => set_to("Enabled"),
        "setinterval" => set_to("Interval"),
        "setontimer" => set_to("OnTimer"),
        "destroy" | "free" => method::<Handle>(lua, move |lua, _| {
            change(lua, |w| {
                w.may_write("createTimer")?;
                if w.timer(id).is_some() {
                    w.timers.remove(&id);
                }
                Ok(())
            })?;
            Ok(MultiValue::new())
        }),
        _ => refuse(lua, format!("{name} of a timer")),
    }
}

fn set(lua: &Lua, id: u64, name: &str, value: Value) -> mlua::Result<()> {
    change(lua, |w| w.may_write("createTimer"))?;
    let set = |work: &dyn Fn(&mut Timer)| {
        change(lua, |w| {
            if let Some(timer) = w.timer(id) {
                let was = (timer.is_running(), timer.interval);
                work(timer);
                // It counts from here, as tables expect.
                if was != (timer.is_running(), timer.interval) {
                    timer.due = Instant::now() + timer.wait();
                }
            }
            Ok(())
        })
    };
    match &*name.to_lowercase() {
        "enabled" => set(&|t| t.enabled = is_true(&value)),
        "interval" => {
            let interval = match value {
                Value::Number(n) => n as i64,
                value => whole(lua, value)?,
            };
            set(&|t| t.interval = interval.max(0) as u64)
        }
        "ontimer" => {
            let run = match value {
                Value::Function(run) => Some(run),
                Value::Nil => None,
                // By its name.
                other => match lua.globals().raw_get(text(lua, other)?)? {
                    Value::Function(run) => Some(run),
                    _ => return Err(mlua::Error::runtime("OnTimer needs a function")),
                },
            };
            set(&|t| t.run.clone_from(&run))
        }
        _ => refuse(lua, format!("{name} of a timer")),
    }
}

/// `interval` and `run` for one that runs once.
fn create(lua: &Lua, (enabled, interval, run): (bool, Option<i64>, Option<Function>)) -> mlua::Result<Handle> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    change(lua, |w| {
        w.may_write("createTimer")?;
        let owner = w.writing.owner;
        if w.timers.values().filter(|t| t.owner == owner).count() >= MOST {
            return Err(format!("this cheat has {MOST} timers already"));
        }
        let (id, now) = (NEXT.fetch_add(1, Relaxed), Instant::now());
        let is_once = run.is_some();
        let interval = interval.map_or(1000, |ms| ms.max(1) as u64);
        let mut timer = Timer { owner, interval, enabled, run, is_once, due: now, born: now };
        timer.due += timer.wait();
        w.timers.insert(id, timer);
        Ok(Handle(id))
    })
}

fn sleep(lua: &Lua, time: Value) -> mlua::Result<()> {
    let time = match time {
        Value::Number(n) => n as i64,
        time => whole(lua, time)?,
    };
    if time > 0 && !change(lua, |w| Ok(w.block.as_ref().is_some_and(|b| b.is_check)))? {
        wait(lua, Duration::from_millis(time as u64), |time| {
            std::thread::sleep(time);
            false
        })?;
    }
    Ok(())
}

pub(crate) fn setup(lua: &Lua, native: &mlua::Table) -> mlua::Result<()> {
    native.set("timer", lua.create_function(create)?)?;
    native.set("sleep", lua.create_function(sleep)?)
}

impl World {
    /// A check leaves those alone that run.
    fn timer(&mut self, id: u64) -> Option<&mut Timer> {
        let is_check = self.block.as_ref().is_some_and(|b| b.is_check);
        self.timers.get_mut(&id).filter(|t| !is_check || t.owner == 0)
    }

    pub fn end_timers(&mut self, owner: u64) {
        self.timers.retain(|_, t| t.owner != owner);
    }

    /// The Lua starts over, or failed: none of what it did to its timers counts. One that stopped itself first, and
    /// then needed the user's yes, has to run again.
    pub fn restore_timers(&mut self, before: Vec<(u64, Timer)>) {
        self.end_timers(self.writing.owner);
        self.timers.extend(before);
    }

    pub fn timers_of(&self, owner: u64) -> Vec<(u64, Timer)> {
        self.timers.iter().filter(|(_, t)| t.owner == owner).map(|(id, t)| (*id, t.clone())).collect()
    }
}

/// Runs a timer once. Lua is set up for it by now. Returns what went wrong.
pub(crate) fn run_timer(state: &State, id: u64, leave: &Leave) -> Option<String> {
    state.world(|w| {
        w.writing.may = !matches!(leave, Leave::None);
        w.writing.only = match leave {
            Leave::For(allowed) => {
                let is_allowed = |chunk: &&String| w.chunks.get(*chunk).is_some_and(|(_, code)| allowed.contains(code));
                Some(w.chunks.keys().filter(is_allowed).cloned().collect())
            }
            _ => None,
        };
    });
    let start = Instant::now();
    let (result, is_once) = if id == TABLE_MAIN {
        let first = |w: &World| w.lines.get(TABLE_CHUNK).map_or(0, |line| line - 1);
        let code = |w: &mut World| Some("\n".repeat(first(w)) + &w.chunks.get(TABLE_CHUNK)?.1);
        let chunk = state
            .lua
            .load(state.world(code).flatten()?)
            .set_name(format!("={TABLE_CHUNK}"))
            .set_mode(mlua::chunk::ChunkMode::Text);
        (chunk.exec(), false)
    } else {
        let (run, is_once) = state.world(|w| w.timers.get(&id).map(|t| (t.run.clone(), t.is_once))).flatten()?;
        (run?.call::<()>(Handle(id)), is_once)
    };
    state.world(|w| {
        // One that has to wait for the user runs again.
        if w.writing.halt.is_some() {
            return None;
        }
        let denied = w.block.as_ref().and_then(|b| b.denied.clone());
        let is_cancelled = w.progress.cancel.load(Relaxed);
        let is_late = !is_cancelled && w.on_time().is_err();
        if is_once {
            w.timers.remove(&id);
        } else if let Some(timer) = w.timers.get_mut(&id) {
            // What it missed is left out. After a long one the others get their time first.
            timer.due = (start + timer.wait()).max(Instant::now() + start.elapsed().min(timer.wait()));
            timer.enabled &= denied.is_none() && !is_late;
        }
        let problem = result.err().map(|e| w.say_where(&plain(&e.to_string())));
        match denied {
            Some(name) => Some(format!("{}. It was stopped", crate::lua::table_script::lacks(&name))),
            None if is_cancelled => Some("it was cut short, as another cheat waited for it".into()),
            None if is_late => Some("it took too long, and was stopped".into()),
            None => problem,
        }
    })?
}

impl World {
    /// `block7:12: text` as the user knows the place.
    fn say_where(&self, problem: &str) -> String {
        let named = |text: &str| -> Option<String> {
            let (chunk, rest) = text.split_once(':')?;
            let (line, rest) = rest.split_once(':')?;
            let (owner, _) = self.chunks.get(chunk)?;
            let owner = if owner.is_empty() { "the table's Lua script" } else { owner };
            Some(format!("line {line} of {owner}: {}", rest.trim()))
        };
        named(problem).unwrap_or_else(|| problem.to_string())
    }
}

/// The session's side.
#[derive(Default)]
pub(crate) struct Timers {
    /// As they were when Lua was last at home.
    known: Vec<Known>,
    /// The one that runs now. When it waits for another entry to be turned, it is among the turns instead.
    pub run: Option<Attempt>,
    pub since: Option<Instant>,
    /// Those that wait for the user's yes.
    asks: Vec<Attempt>,
    /// What the timers of each cheat have said: not again and again.
    told: HashMap<u64, HashSet<String>>,
    /// What all of them did to the table, one step to undo: the revision before and after.
    table: Option<(u64, u64)>,
}

struct Known {
    id: u64,
    owner: u64,
    interval: Duration,
    due: Instant,
    born: Instant,
}

impl Session {
    /// How often the Lua of a cheat goes on by itself, the fastest of its timers. None when it has none, or only for a
    /// moment: many turn their own cheat off that way.
    pub fn timer(&self, entry: NodeId) -> Option<Duration> {
        let number = self.scripts.iter().find(|on| on.entry == entry)?.number;
        let own = self.timers.known.iter().filter(|t| t.owner == number && t.born.elapsed() > Duration::from_secs(1));
        own.map(|t| t.interval).min()
    }

    /// Its cheat stays on.
    pub(crate) fn stop_timers(&mut self, entry: NodeId) {
        let Some(on) = self.scripts.iter().find(|on| on.entry == entry) else { return };
        let (number, name) = (on.number, self.name_of(on));
        self.end_timers(number);
        self.say(format!("{name}: its timers were stopped. It is still on"), false);
    }

    /// None of this cheat runs any more, not even the one that does right now.
    pub(crate) fn end_timers(&mut self, number: u64) {
        let is_own = |attempt: &Option<Attempt>| attempt.as_ref().is_some_and(|a| a.number == number);
        if is_own(&self.timers.run) {
            self.timers.run = None;
        }
        self.timers.asks.retain(|a| a.number != number);
        self.timers.known.retain(|t| t.owner != number);
        self.timers.told.remove(&number);
        if let Some(script) = &mut self.table_script {
            script.change(move |w| w.end_timers(number));
        }
    }

    /// Of cheats. Those of the table's own script go on with the next game.
    pub(crate) fn end_all_timers(&mut self) {
        let table = self.table_run.as_ref().map(|t| t.number);
        let mut old = std::mem::take(&mut self.timers);
        self.timers.run = old.run.take_if(|a| Some(a.number) == table);
        old.asks.retain(|a| Some(a.number) == table);
        old.known.retain(|t| Some(t.owner) == table);
        (self.timers.asks, self.timers.known, self.timers.since) = (old.asks, old.known, old.since);
        if let Some(script) = &mut self.table_script {
            script.change(World::end_cheat_timers);
        }
    }

    /// Whether there are any but those of this one.
    pub(crate) fn has_timers(&self, but: Option<u64>) -> bool {
        self.timers.known.iter().any(|t| Some(t.owner) != but)
    }

    fn is_table(&self, number: u64) -> bool {
        self.table_run.as_ref().is_some_and(|t| t.number == number)
    }

    /// The table's own script or one of its timers is at it.
    pub(crate) fn is_table_running(&self) -> bool {
        self.timers.run.as_ref().is_some_and(|run| self.is_table(run.number))
    }

    /// The table's script is about to run, or does for the first time. Cheats may need what it makes.
    pub fn is_table_script_starting(&self) -> bool {
        self.table_run.as_ref().is_some_and(|t| t.is_next)
            || self.timers.run.as_ref().is_some_and(|a| a.timer == Some(TABLE_MAIN))
    }

    pub(crate) fn wait_for_answer(&mut self, attempt: Attempt) {
        self.timers.asks.push(attempt);
    }

    /// Once it is allowed and Lua is there.
    pub(crate) fn run_table_script(&mut self) {
        let next = self.table_run.as_ref().filter(|t| t.is_next).map(|t| t.number);
        if let Some(number) = next
            && self.timers.run.is_none()
            && self.lua_is_home()
        {
            self.start_timer(TABLE_MAIN, number);
            if let Some(run) = &mut self.table_run {
                run.is_next = self.timers.run.is_none();
            }
        }
    }

    /// Those of entries that are no longer in the table: nobody could see or stop them.
    pub(crate) fn end_lost_timers(&mut self) {
        let doc = self.table.doc();
        let is_lost = |on: &&crate::script::On| !doc.attached(on.entry);
        let lost: Vec<u64> = self.scripts.iter().filter(is_lost).map(|on| on.number).collect();
        for number in lost {
            self.end_timers(number);
        }
    }

    /// What a timer waits for the user with.
    pub(crate) fn asking_timers(&self) -> &[Attempt] {
        &self.timers.asks
    }

    pub(crate) fn is_timer_running(&self, number: u64) -> bool {
        self.timers.run.as_ref().is_some_and(|run| run.number == number)
    }

    /// After the entry that it wanted to have turned.
    pub(crate) fn resume_timer(&mut self, attempt: Option<Attempt>) {
        (self.timers.run, self.timers.since) = (attempt, Some(Instant::now()));
    }

    /// How long there is nothing to do for timers.
    pub(crate) fn rest(&self) -> Duration {
        const SOON: Duration = Duration::from_millis(1);
        const LONG: Duration = Duration::from_secs(1);
        if self.timers.run.is_some() || self.turns.iter().any(Turn::is_timer) {
            let is_new = self.timers.since.is_some_and(|s| s.elapsed() < Duration::from_millis(20));
            return if is_new { SOON } else { 5 * SOON };
        }
        let now = Instant::now();
        let next = self.due().map(|t| t.due.saturating_duration_since(now)).min().unwrap_or(LONG);
        // Whatever holds them up now takes a while.
        next.max(if next.is_zero() { 5 * SOON } else { SOON })
    }

    /// Those that may run when their time has come.
    fn due(&self) -> impl Iterator<Item = &Known> {
        let busy = self.busy_entries();
        let is_asking = |number: u64| self.timers.asks.iter().any(|a| a.number == number);
        let is_free = move |t: &&Known| {
            let on = self.scripts.iter().find(|on| on.number == t.owner);
            (self.is_table(t.owner) || on.is_some_and(|on| !busy.contains(&on.entry))) && !is_asking(t.owner)
        };
        self.timers.known.iter().filter(is_free)
    }

    /// Whether the Lua of a cheat or of a check is about to run. It goes first.
    fn is_lua_wanted(&self) -> bool {
        let wants = |a: &Attempt| !a.has_run() && a.question.is_none();
        self.turns.front().is_some_and(|turn| turn.attempt.as_ref().is_none_or(wants))
            || self.check.as_ref().and_then(|c| c.attempt()).is_some_and(wants)
    }

    pub(crate) fn poll_timers(&mut self) {
        if let Some(attempt) = self.timers.run.take() {
            let Some(attempt) = self.go_on_ticking(attempt) else { return self.poll_timers() };
            if let Some(nested) = self.nested.take() {
                // It waits for another entry, so that one is next.
                self.turns.push_front(Turn::of_timer(attempt));
                self.push_nested(nested);
                if let Err(e) = self.go_on_turning() {
                    self.say(e, true);
                }
                return;
            }
            let is_main = attempt.timer == Some(TABLE_MAIN);
            if !is_main && self.is_lua_wanted() && self.timers.since.is_some_and(|s| s.elapsed() > PATIENCE) {
                attempt.cancel();
            }
            self.timers.run = Some(attempt);
            return;
        }
        if self.turns.iter().any(Turn::is_timer) || !self.lua_is_home() {
            return;
        }
        self.run_table_script();
        if self.timers.run.is_some() {
            return;
        }
        self.look_at_timers();
        let now = Instant::now();
        let next = self.due().filter(|t| t.due <= now).min_by_key(|t| t.due).map(|t| (t.id, t.owner));
        if self.is_lua_wanted() {
            return;
        }
        if let Some((id, number)) = next {
            self.start_timer(id, number);
        }
    }

    fn look_at_timers(&mut self) {
        let known = self.table_script.as_ref().and_then(|script| {
            script.look(|w| {
                let running = w.timers.iter().filter(|(_, t)| t.owner != 0 && t.is_running());
                let known = running.map(|(id, t)| Known {
                    id: *id,
                    owner: t.owner,
                    interval: t.wait(),
                    due: t.due,
                    born: t.born,
                });
                known.collect::<Vec<_>>()
            })
        });
        self.timers.known = known.unwrap_or_default();
    }

    fn start_timer(&mut self, id: u64, number: u64) {
        let (mut attempt, text, leave) = if let Some(run) = self.table_run.as_ref().filter(|t| t.number == number) {
            let mut attempt = Attempt::new("Table script".into(), &run.code, Section::Enable, Traces::default());
            attempt.assembled = run.assembled.clone();
            (attempt, run.code.clone(), run.leave.clone())
        } else {
            let Some(on) = self.scripts.iter().find(|on| on.number == number) else { return };
            let mut attempt = Attempt::new(self.name_of(on), &on.text, Section::Enable, on.traces.clone());
            (attempt.entry, attempt.assembled) = (Some(on.entry), on.assembled.clone());
            (attempt, on.text.clone(), on.leave.clone())
        };
        let is_free = self.consent.rule == LuaRule::Always;
        attempt.leave = if is_free { Leave::Any } else { leave };
        (attempt.number, attempt.timer) = (number, Some(id));
        attempt.before = Before::since(self.timers.table);
        let job = Job {
            entry: attempt.entry,
            name: attempt.name.clone(),
            section: Section::Enable,
            blocks: Vec::new(),
            later: Vec::new(),
            work: Work { is_table: self.is_table(number), ..Work::default() },
            leave: attempt.leave.clone(),
            extra: Vec::new(),
            number,
            assembled: attempt.assembled.clone(),
            timer: Some((id, text)),
        };
        match self.run_blocks(job) {
            Ok(None) => return,
            Ok(blocks) => attempt.blocks = blocks,
            Err(e) => {
                self.end_timers(number);
                return self.warn(format!("{}: its timers were stopped: {e}", attempt.name));
            }
        }
        (self.timers.run, self.timers.since) = (Some(attempt), Some(Instant::now()));
    }

    /// None once it is done, for this time.
    pub(crate) fn go_on_ticking(&mut self, mut attempt: Attempt) -> Option<Attempt> {
        let number = attempt.number;
        let ended = match self.hear(&mut attempt) {
            Ok(None) => return Some(attempt),
            ended => ended,
        };
        attempt.blocks = None;
        self.lua_is_home();
        match ended {
            Ok(Some(Ended::Done { work, journal, changes, problem, .. })) => {
                let mut work = *work;
                let changed = self.take_in(&mut attempt.before, *changes);
                self.timers.table = attempt.before.table;
                if let Some(script) = &mut self.table_script
                    && script.take_over(&mut work)
                {
                    self.names_revision += 1;
                }
                for text in work.said {
                    self.tell_once(number, &attempt.name, text, false);
                }
                let problem = changed.err().into_iter().chain(problem).next();
                if let Some(problem) = &problem
                    && attempt.timer == Some(TABLE_MAIN)
                {
                    self.warn(format!("The table's Lua script stopped: {problem}"));
                } else if let Some(problem) = problem {
                    self.tell_once(number, &attempt.name, format!("its timer: {problem}"), true);
                }
                self.keep(&attempt, journal);
            }
            Ok(Some(Ended::Asks(asked))) if self.is_table(number) => self.ask_for_table(attempt, asked),
            Ok(Some(Ended::Asks(asked))) => match self.ask(&mut attempt, asked) {
                Ok(()) if attempt.question.is_some() => self.timers.asks.push(attempt),
                Ok(()) => self.allow(number, attempt.leave.clone()),
                Err(e) => {
                    self.end_timers(number);
                    self.warn(format!("{}: its timers were stopped: {e}", attempt.name));
                }
            },
            Err(e) => {
                self.end_timers(number);
                self.warn(format!("{}: its timers were stopped: {e}", attempt.name));
            }
            Ok(None) => {}
        }
        None
    }

    fn keep(&mut self, attempt: &Attempt, journal: Option<crate::lua::write::Journal>) {
        let mut assembled = journal.map(|journal| journal.keep()).unwrap_or_default();
        if let Some(on) = self.scripts.iter_mut().find(|on| on.number == attempt.number) {
            on.assembled = assembled;
            return;
        }
        if let Some(run) = self.table_run.as_mut().filter(|t| t.number == attempt.number) {
            run.assembled = assembled;
            return;
        }
        // It turned its own cheat off, and that knew nothing of what it had done just before. The rest has been put
        // back, and may be there again by now: the cheat may be on once more.
        assembled.forget(&attempt.assembled);
        let Some(process) = self.process.clone() else { return };
        if let Err(e) = assembled.put_back(&process) {
            self.warn(format!("{}: {e}. Restarting the game gets rid of it", attempt.name));
        }
    }

    /// The answer to what a timer waited with.
    pub(crate) fn answer_timer(&mut self, id: u64, yes: bool) -> bool {
        let is_it = |a: &Attempt| a.question.as_ref().is_some_and(|q| q.id == id);
        let Some(at) = self.timers.asks.iter().position(is_it) else { return false };
        let mut attempt = self.timers.asks.remove(at);
        let Some(question) = attempt.question.take() else { return true };
        if yes {
            let leave = self.said_yes(question);
            match self.is_table(attempt.number) {
                true => self.allow_table(attempt.timer == Some(TABLE_MAIN), leave),
                false => self.allow(attempt.number, leave),
            }
        } else if self.is_table(attempt.number) {
            self.end_timers(attempt.number);
            self.end_table_run();
            self.say("The table's Lua script does not run", false);
        } else {
            self.end_timers(attempt.number);
            self.say(format!("{}: its timers were stopped. It is still on", question.name), false);
        }
        true
    }

    /// It goes for turning the cheat off too.
    pub(crate) fn allow(&mut self, number: u64, leave: Leave) {
        let of_cheat = self.scripts.iter_mut().find(|on| on.number == number).map(|on| &mut on.leave);
        let of_table = self.table_run.as_mut().filter(|t| t.number == number).map(|t| &mut t.leave);
        let Some(now) = of_cheat.or(of_table) else { return };
        if let Leave::For(more) = leave {
            // What was allowed before still is.
            *now = Leave::For(match &*now {
                Leave::For(before) => Arc::new(before.union(&more).cloned().collect()),
                _ => more,
            });
        }
    }

    /// A timer says the same again and again.
    pub(crate) fn tell_once(&mut self, number: u64, name: &str, text: String, is_error: bool) {
        let told = self.timers.told.entry(number).or_default();
        if told.len() >= MOST_TOLD || !told.insert(text.clone()) {
            return;
        }
        let text = format!("{name}: {text}");
        if is_error { self.warn(text) } else { self.say(text, false) }
    }
}
