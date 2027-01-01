//! Lua that turns other entries on or off, while its own cheat is still being turned.
//!
//! As tables expect that happens at once: what the other one registered or wrote is there on the next line. The
//! block waits in its thread and sends a [`Wish`]; the session turns the other entry, with a question of its own when
//! that one's Lua writes, and answers. The Lua of the other one runs on the thread that waits, as Lua can only be
//! used by one.
//!
//! An entry that is being turned does not start over, so entries that turn each other on do come to an end.

use crate::lua::block::{Done, Job, run_task};
use crate::lua::boxes::Shown;
use crate::lua::records::{RecordEdit, Records};
use crate::lua::table_script::{Named, State, World};
use crate::lua::write::{Note, Shared, Writing, change};
use crate::script::{Attempt, Turn};
use crate::{Action, EntryKind, Session};
use mlua::Lua;
use scry_core::process::Process;
use scry_core::scan::Progress;
use scry_core::script::Section;
use scry_table::NodeId;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

/// Each takes some of the thread's stack.
const DEEPEST: usize = 12;
/// How often one part of a script may turn others on or off.
const MOST_TURNS: usize = 2000;

pub(crate) enum FromLua {
    Wish(Box<Wish>),
    /// A box for the user. The block waits for the reply, which comes by a way of its own.
    Show(Box<Shown>),
    Done(Box<Done>),
}

pub(crate) enum ToLua {
    /// The Lua of the entry that is being turned.
    Run(Box<Task>),
    /// It is done, or failed: how things are now.
    Go(Box<Seen>),
}

/// The block's end of the line to the session.
pub(crate) struct Desk {
    pub send: Sender<FromLua>,
    pub answers: Receiver<ToLua>,
}

/// All that it takes to run the blocks of a section.
pub(crate) struct Task {
    pub job: Job,
    pub progress: Arc<Progress>,
    /// Only the table's own script runs without one.
    pub process: Option<Arc<Process>>,
    pub notes: Shared<Note>,
    pub desk: Desk,
    /// When it runs while another one waits.
    pub seen: Option<Seen>,
}

/// What a block did to the table, and what it named.
#[derive(Default)]
pub(crate) struct Changes {
    pub edits: Vec<RecordEdit>,
    /// The revision of the table that those are for.
    pub base: u64,
    pub names: HashMap<String, Option<u64>>,
    pub held: Vec<(NodeId, Vec<u8>)>,
    pub speed: Option<f64>,
    /// What the table's own script named.
    pub named: Option<Named>,
}

pub(crate) struct Wish {
    entries: Vec<NodeId>,
    on: bool,
    changes: Changes,
}

pub(crate) struct Seen {
    records: Records,
    registered: HashMap<String, u64>,
    /// Why nothing was turned: then the block has to stop.
    problem: Option<String>,
}

/// What an attempt changed outside the game before it was done, to put it back when it fails.
#[derive(Default)]
pub(crate) struct Before {
    /// The table's revision before and after.
    pub table: Option<(u64, u64)>,
    /// Names, what they stood for, and what they stand for now.
    names: Vec<(String, Option<u64>, Option<u64>)>,
    /// Held values, as they were.
    held: Vec<(NodeId, Option<Vec<u8>>)>,
    /// The game speed, as it was and as it is now.
    speed: Option<(f64, f64)>,
}

impl Before {
    /// For what goes on with the same step to undo.
    pub fn since(table: Option<(u64, u64)>) -> Self {
        Before { table, ..Before::default() }
    }
}

/// What belongs to the run that waits.
pub(crate) struct Paused {
    until: Instant,
    progress: Arc<Progress>,
    block: Option<crate::lua::block::Work>,
    writing: Writing,
    desk: Option<Desk>,
}

impl World {
    pub fn pause(&mut self) -> Paused {
        self.depth += 1;
        // Counts on, so that no two runs have the same number.
        let (memory, running) = (self.writing.memory.clone(), self.writing.running.clone());
        let writing = Writing { run: self.writing.run, memory, running, ..Writing::default() };
        Paused {
            until: self.until,
            progress: std::mem::take(&mut self.progress),
            block: self.block.take(),
            writing: std::mem::replace(&mut self.writing, writing),
            desk: self.desk.take(),
        }
    }

    pub fn go_on(&mut self, paused: Paused) {
        self.depth -= 1;
        (self.until, self.progress, self.block) = (paused.until, paused.progress, paused.block);
        (self.writing, self.desk) = (paused.writing, paused.desk);
    }

    pub fn see(&mut self, seen: Seen) -> Result<(), String> {
        (self.records, self.registered) = (Some(seen.records), seen.registered);
        seen.problem.map_or(Ok(()), Err)
    }

    /// What was done to the table so far, to be handed over.
    pub fn take_changes(&mut self) -> Changes {
        let names = self.block.as_ref().map(|b| b.names.clone()).unwrap_or_default();
        let speed = self.writing.speed.take();
        let named = self.named();
        let Some(records) = &mut self.records else { return Changes { names, speed, named, ..Changes::default() } };
        let (edits, held) = (std::mem::take(&mut records.edits), std::mem::take(&mut records.held));
        Changes { edits, base: records.base, names, held, speed, named }
    }
}

/// Has the session turn these on or off, and waits for it. Afterwards one has to look whether they are.
pub(crate) fn wish(lua: &Lua, entries: Vec<NodeId>, on: bool) -> mlua::Result<()> {
    let start = Instant::now();
    let desk = change(lua, |w| {
        w.on_time()?;
        if w.depth >= DEEPEST {
            return Err("too many entries turn each other on or off".into());
        }
        w.writing.turned += 1;
        if w.writing.turned > MOST_TURNS {
            return Err("this Lua turns entries on or off too often".into());
        }
        let changes = w.take_changes();
        let desk = w.desk.take().ok_or("entries cannot be turned on or off here")?;
        desk.send.send(FromLua::Wish(Box::new(Wish { entries, on, changes }))).map_err(|_| "cancelled")?;
        Ok(desk)
    })?;
    loop {
        // Fails when the attempt is gone: cancelled, or the game is.
        match desk.answers.recv() {
            Ok(ToLua::Run(task)) => run_task(&State::of(lua)?, *task),
            Ok(ToLua::Go(seen)) => {
                return change(lua, |w| {
                    w.desk = Some(desk);
                    w.until += start.elapsed();
                    w.see(*seen)
                });
            }
            Err(_) => return Err(mlua::Error::runtime("cancelled")),
        }
    }
}

impl Session {
    pub(crate) fn seen(&self, problem: Option<String>) -> Seen {
        Seen { records: self.records(), registered: self.registered.clone(), problem }
    }

    /// Takes over what a block has done to the table by now. All that one part of a script does is one step to undo,
    /// unless something else changed the table in between.
    pub(crate) fn take_in(&mut self, before: &mut Before, changes: Changes) -> Result<(), String> {
        for (name, at) in changes.names {
            let was = self.registered.get(&name).copied();
            if was != at {
                match at {
                    Some(at) => _ = self.registered.insert(name.clone(), at),
                    None => _ = self.registered.remove(&name),
                }
                before.names.push((name, was, at));
            }
        }
        if let Some(named) = changes.named
            && let Some(script) = &mut self.table_script
        {
            self.names_revision += u64::from(script.hear(named));
        }
        if let Some(speed) = changes.speed {
            let was = before.speed.map_or_else(|| self.speed(), |(was, _)| was);
            self.set_speed(speed)?;
            before.speed = Some((was, self.speed()));
        }
        if !changes.edits.is_empty() {
            let first = self.table.revision();
            if first != changes.base {
                return Err("the table was changed while this Lua ran, so what it does to the table is left out. Try \
                            again"
                    .into());
            }
            let held: Vec<_> = self.frozen.iter().map(|(entry, bytes)| (*entry, bytes.clone())).collect();
            self.apply(Action::EditRecords(changes.edits))?;
            // Those that it moved elsewhere are let go.
            let gone = held.into_iter().filter(|(entry, _)| !self.frozen.contains_key(entry));
            before.held.extend(gone.map(|(entry, bytes)| (entry, Some(bytes))));
            let last = self.table.revision();
            before.table = Some(match before.table {
                Some((start, end)) if end == first => {
                    self.table.join_since(start);
                    (start, last)
                }
                _ => (first, last),
            });
        }
        for (entry, bytes) in changes.held {
            if let Some(held) = self.frozen.get_mut(&entry) {
                before.held.push((entry, Some(std::mem::replace(held, bytes))));
            }
        }
        Ok(())
    }

    /// Values at once. Scripts are returned, to be turned before the block goes on.
    pub(crate) fn grant(&mut self, attempt: &mut Attempt, wish: Wish) -> Result<Option<Turn>, String> {
        self.take_in(&mut attempt.before, wish.changes)?;
        // What is only a value is held here. Scripts, groups and what takes others along go through a turn.
        let (values, others): (Vec<_>, Vec<_>) = wish
            .entries
            .into_iter()
            .partition(|e| matches!(self.kind(*e), EntryKind::Value(..)) && self.with_children(*e, wish.on).len() == 1);
        let mut all = Vec::new();
        for entry in others {
            for one in self.with_children(entry, wish.on) {
                if !all.contains(&one) {
                    all.push(one);
                }
            }
        }
        for entry in values {
            let was = self.frozen.get(&entry).cloned();
            // Without an address there is nothing to hold, and the block is not at fault.
            if self.run(Action::Freeze { entry, on: wish.on }) {
                attempt.before.held.push((entry, was));
            }
        }
        if wish.on {
            all.retain(|e| !self.is_active(*e));
        } else {
            all.retain(|e| self.is_active(*e));
            // Scripts, the latest first, as it may build on an earlier one. The rest after them.
            all.sort_by_key(|e| std::cmp::Reverse(self.scripts.iter().position(|on| on.entry == *e)));
        }
        let entries: VecDeque<NodeId> = all.into();
        Ok((!entries.is_empty()).then(|| Turn::nested(entries, wish.on)))
    }

    /// After a failure: what its Lua did to the table, to names and to held values. What it turned on or off stays
    /// so, as tables expect: it is there to be seen, and to be turned.
    pub(crate) fn give_up(&mut self, attempt: &mut Attempt) {
        // What it did counts, whatever becomes of the rest.
        if attempt.timer.is_some() {
            return;
        }
        if attempt.section == Section::Enable {
            self.end_timers(attempt.number);
        }
        let before = std::mem::take(&mut attempt.before);
        for (entry, bytes) in before.held.into_iter().rev() {
            match bytes {
                Some(bytes) => _ = self.frozen.insert(entry, bytes),
                None => _ = self.frozen.remove(&entry),
            }
        }
        for (name, was, now) in before.names.into_iter().rev() {
            if self.registered.get(&name).copied() == now {
                match was {
                    Some(at) => _ = self.registered.insert(name, at),
                    None => _ = self.registered.remove(&name),
                }
            }
        }
        if let Some((was, now)) = before.speed
            && self.speed() == now
            && let Err(e) = self.set_speed(was)
        {
            self.warn(format!("{}: the game's speed was not put back: {e}", attempt.name));
        }
        if let Some((_, last)) = before.table {
            if self.table.revision() == last && self.would_lose(&Action::Undo).is_empty() {
                let _ = self.apply(Action::Undo);
            } else {
                let text = "what its Lua changed in the table was not put back. Undo does that";
                self.warn(format!("{}: {text}", attempt.name));
            }
        }
    }
}
