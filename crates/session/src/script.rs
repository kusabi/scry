//! Turning the table's scripts on and off.

use crate::lua::block::{Blocks, Ended, Job, Work, read_through};
use crate::lua::boxes::Shown;
use crate::lua::code::Assembled;
use crate::lua::consent::{Leave, LuaRule, Question};
use crate::lua::table_script::OTHER;
use crate::lua::turns::{Before, Changes, FromLua, ToLua};
use crate::lua::write::Journal;
use crate::{Action, EntryKind, Running, Session};
use scry_core::scan::Progress;
use scry_core::script::{Env, Found, Mistake, Outcome, Ran, Script, Section, Traces, read, run_script, search};
use scry_table::{Document, NodeId};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

/// How long Lua that turns one entry after the other may keep the session for itself.
const HOLD: Duration = Duration::from_millis(20);

/// A script that is on.
pub(crate) struct On {
    pub entry: NodeId,
    /// Another one each time it is turned on, so that nothing of the last time counts for this one.
    pub number: u64,
    /// What it was called, for when its entry is gone.
    name: String,
    /// What it said back then.
    pub text: Arc<str>,
    /// What it left in the game.
    pub traces: Traces,
    /// The same of what its Lua had assembled.
    pub assembled: Assembled,
    /// What the user allowed its Lua. Turning it off needs no leave.
    pub leave: Leave,
}

impl On {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Entries to turn on or off one after the other, up to the first that fails.
pub(crate) struct Turn {
    pub entries: VecDeque<NodeId>,
    pub on: bool,
    /// How far the first of them is.
    pub attempt: Option<Attempt>,
    /// The Lua of the one behind it waits for this.
    pub is_nested: bool,
}

impl Turn {
    pub fn nested(entries: VecDeque<NodeId>, on: bool) -> Self {
        Turn { entries, on, attempt: None, is_nested: true }
    }

    /// Without entries: a timer that waits for the ones before it.
    pub fn of_timer(attempt: Attempt) -> Self {
        Turn { entries: VecDeque::new(), on: true, attempt: Some(attempt), is_nested: false }
    }

    pub fn is_timer(&self) -> bool {
        self.attempt.as_ref().is_some_and(|a| a.timer.is_some())
    }
}

/// One part of a script. Its Lua runs once, first. Then it starts over after each search, with what that found.
pub(crate) struct Attempt {
    pub entry: Option<NodeId>,
    /// See `On::number`.
    pub number: u64,
    /// Not a part of a script, but a timer of one that is on.
    pub timer: Option<u64>,
    pub name: String,
    text: Arc<str>,
    pub section: Section,
    /// What it left in the game when it was turned on.
    traces: Traces,
    pub assembled: Assembled,
    pub blocks: Option<Blocks>,
    /// Once its Lua has returned.
    script: Option<Script>,
    /// What that did besides, which only counts when all goes well.
    work: Work,
    found: Found,
    search: Option<Running<Result<Found, Mistake>>>,
    pub leave: Leave,
    /// Code it turned out to need while it ran.
    pub extra: Vec<String>,
    pub question: Option<Question>,
    /// The box that its Lua waits at.
    pub shown: Option<Shown>,
    /// No more boxes: they close at once.
    pub is_dismissed: bool,
    /// Puts back what its Lua wrote, unless all goes well.
    journal: Option<Journal>,
    /// The same for the table, see `Session::give_up`.
    pub before: Before,
    /// Why its Lua cannot go on after the entry that it wanted to turn.
    problem: Option<String>,
    /// The console keeps what Lua said and returned, instead of the messages.
    pub is_console: bool,
    pub said: Vec<String>,
    pub returned: Vec<String>,
}

impl Attempt {
    pub(crate) fn new(name: String, text: &str, section: Section, traces: Traces) -> Self {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        Attempt {
            entry: None,
            number: NUMBER.fetch_add(1, Relaxed),
            timer: None,
            assembled: Assembled::default(),
            name,
            text: text.into(),
            section,
            traces,
            blocks: None,
            script: None,
            work: Work::default(),
            found: Found::new(),
            search: None,
            leave: Leave::None,
            extra: Vec::new(),
            question: None,
            shown: None,
            is_dismissed: false,
            journal: None,
            before: Before::default(),
            problem: None,
            is_console: false,
            said: Vec::new(),
            returned: Vec::new(),
        }
    }

    /// Whether its Lua runs or has run.
    pub fn has_run(&self) -> bool {
        self.blocks.is_some() || self.script.is_some()
    }

    pub fn cancel(&self) {
        if let Some(blocks) = &self.blocks {
            blocks.from.progress.cancel.store(true, Relaxed);
        }
    }
}

impl Attempt {
    pub(crate) fn journal_out(&mut self) -> Option<Journal> {
        self.journal.take()
    }

    pub(crate) fn work_names(&self) -> Vec<(String, Option<u64>)> {
        self.work.names.iter().map(|(n, a)| (n.clone(), *a)).collect()
    }

    pub(crate) fn work_mut(&mut self) -> &mut Work {
        &mut self.work
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if let Some(search) = &self.search {
            search.progress.cancel.store(true, Relaxed);
        }
        self.cancel();
    }
}

/// A look for mistakes in a script.
pub struct ScriptCheck {
    pub text: String,
    /// None while it still searches.
    pub result: Option<Result<String, Mistake>>,
    attempt: Option<Attempt>,
    /// How many bytes turning it on writes.
    on: usize,
    has_lua: bool,
    writes_lua: bool,
}

impl ScriptCheck {
    pub(crate) fn attempt(&self) -> Option<&Attempt> {
        self.attempt.as_ref()
    }

    /// How far a running search is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        let search = self.attempt.as_ref().and_then(|a| a.search.as_ref());
        search.map_or(0.0, |s| s.progress.fraction())
    }
}

impl Session {
    /// The scripts that nobody could turn off any more after this, by name, in the order they were turned on.
    /// `Action::LetGo` stands for closing the program.
    pub fn would_lose(&self, action: &Action) -> Vec<(NodeId, String)> {
        // What a game had in it is gone with it.
        if !self.process.as_ref().is_some_and(|p| p.is_alive()) {
            return Vec::new();
        }
        let doc = self.table.doc();
        let is_lost = |on: &&On| match action {
            Action::Attach(_) | Action::Detach | Action::NewTable | Action::OpenTable(_) | Action::LetGo => true,
            Action::RestoreRecovery(_) => true,
            Action::RemoveEntries(entries) => {
                doc.attached(on.entry) && entries.iter().any(|e| doc.is_inside(on.entry, *e))
            }
            Action::Undo | Action::Redo => {
                let next = if matches!(action, Action::Undo) { self.table.before() } else { self.table.after() };
                // Nor may it become something else: Lua can make a script of an entry.
                let is_script = |next: &Document| {
                    next.attached(on.entry)
                        && next.child_text(on.entry, "VariableType").as_deref() == Some("Auto Assembler Script")
                };
                doc.attached(on.entry) && next.is_some_and(|next| !is_script(next))
            }
            _ => false,
        };
        self.scripts.iter().filter(is_lost).map(|on| (on.entry, self.name_of(on))).collect()
    }

    pub(crate) fn name_of(&self, on: &On) -> String {
        if self.table.doc().attached(on.entry) { self.table.description(on.entry) } else { on.name.clone() }
    }

    /// The latest first, as it may build on an earlier one. Stops at the first that fails.
    pub(crate) fn turn_off(&mut self, entries: &[NodeId]) -> Result<(), String> {
        let on = self.scripts.iter().rev().map(|on| on.entry).filter(|e| entries.contains(e));
        self.turn(on.collect(), false)
    }

    /// Does it at once when nothing has to be searched for. Else, and after others that wait, it goes on in `poll`.
    pub(crate) fn turn(&mut self, mut entries: VecDeque<NodeId>, on: bool) -> Result<(), String> {
        entries.retain(|e| self.turning(*e).is_none());
        self.turn_error = None;
        if entries.is_empty() {
            return Ok(());
        }
        // What goes off does not wait at a box, nor behind what may show one.
        let is_off = !on && entries.iter().any(|e| self.scripts.iter().any(|s| s.entry == *e));
        if is_off {
            self.close_boxes();
        }
        let is_first = self.turns.is_empty();
        let turn = Turn { entries, on, attempt: None, is_nested: false };
        let waits = |t: &Turn| t.on && !t.is_nested && t.attempt.is_none();
        let ahead = if is_off { self.turns.iter().rev().take_while(|t| waits(t)).count() } else { 0 };
        // Never ahead of what runs.
        let ahead = ahead.min(self.turns.len().saturating_sub(1));
        self.turns.insert(self.turns.len() - ahead, turn);
        if is_first { self.go_on_turning() } else { Ok(()) }
    }

    /// How far the search of an entry is that is being turned on or off, from 0 to 1. None when it is not.
    pub fn turning(&self, entry: NodeId) -> Option<f32> {
        let is_next = |t: &Turn| t.entries.front() == Some(&entry);
        if let Some(attempt) = self.turns.front().filter(|t| is_next(t)).and_then(|t| t.attempt.as_ref()) {
            return Some(attempt.search.as_ref().map_or(0.0, |s| s.progress.fraction()));
        }
        self.turns.iter().any(|t| t.entries.contains(&entry)).then_some(0.0)
    }

    pub fn is_turning(&self) -> bool {
        !self.turns.is_empty()
    }

    /// Those turned off together with it, but after it, stay on: it may build on them.
    pub(crate) fn cancel_turning(&mut self, entry: NodeId) {
        let mut dropped = Vec::new();
        for i in 0..self.turns.len() {
            let Some(at) = self.turns[i].entries.iter().position(|e| *e == entry) else { continue };
            self.turns[i].entries.truncate(at);
            if at == 0 {
                dropped.extend(self.turns[i].attempt.take());
                // Those before it are only turned because its Lua wants that.
                for before in (0..i).rev().take_while(|b| self.turns[*b].is_nested).collect::<Vec<_>>() {
                    self.turns[before].entries.clear();
                    dropped.extend(self.turns[before].attempt.take());
                }
            }
        }
        self.turns.retain(|t| !t.entries.is_empty() || t.is_timer());
        for mut attempt in dropped {
            self.give_up(&mut attempt);
        }
    }

    /// The game is gone, or Scry goes.
    pub(crate) fn drop_turns(&mut self) {
        for mut turn in std::mem::take(&mut self.turns) {
            if let Some(attempt) = &mut turn.attempt {
                self.give_up(attempt);
            }
        }
    }

    pub(crate) fn poll_scripts(&mut self) {
        if self.is_turning() && self.process.as_ref().is_some_and(|p| !p.is_alive()) {
            // Whatever was not found is not the script's fault.
            self.drop_turns();
        }
        while let Err(e) = self.go_on_turning() {
            // The AI is told, and the user who plays on is not to be called.
            if self.ai.has_failed { self.warn(e) } else { self.say(e, true) }
        }
        self.close_boxes_in_the_way();
        self.poll_timers();
        self.go_on_checking();
        self.go_on_console();
        self.poll_notes();
    }

    /// Before the one whose Lua wants it.
    pub(crate) fn push_nested(&mut self, mut nested: Turn) {
        nested.entries.retain(|e| self.turning(*e).is_none());
        if !nested.entries.is_empty() {
            self.turns.push_front(nested);
        }
    }

    /// Up to the next search, or the first that fails. The others of that turn are dropped then.
    pub(crate) fn go_on_turning(&mut self) -> Result<(), String> {
        let start = Instant::now();
        while let Some(mut turn) = self.turns.pop_front() {
            if turn.is_timer() {
                // What it wanted is done.
                self.resume_timer(turn.attempt);
                continue;
            }
            match self.turn_next(&mut turn) {
                Ok(true) => {
                    turn.entries.pop_front();
                    turn.attempt = None;
                    if !turn.entries.is_empty() {
                        self.turns.push_front(turn);
                    }
                }
                Ok(false) => {
                    self.turns.push_front(turn);
                    let Some(nested) = self.nested.take() else { break };
                    self.push_nested(nested);
                    // The window waits meanwhile.
                    if start.elapsed() > HOLD {
                        break;
                    }
                }
                // One of several going on: the rest do not depend on it, only what is inside it does.
                Err(e)
                    if turn.on && {
                        // Only looked at: when there is no other, the failed one has to stay for the arm below.
                        let doc = self.table.doc();
                        let mut all = turn.entries.iter();
                        all.next().is_some_and(|failed| all.any(|e| !doc.is_inside(*e, *failed)))
                    } =>
                {
                    let failed = turn.entries.pop_front();
                    let doc = self.table.doc();
                    turn.entries.retain(|e| failed.is_none_or(|failed| !doc.is_inside(*e, failed)));
                    turn.attempt = None;
                    self.say(e, true);
                    self.turns.push_front(turn);
                }
                // The one that wanted it looks at `Active`, and goes on.
                Err(e) if turn.is_nested => match self.turns.front().filter(|t| t.is_timer()) {
                    Some(Turn { attempt: Some(by), .. }) => {
                        let (number, name) = (by.number, by.name.clone());
                        self.tell_once(number, &name, format!("its timer: {e}"), true);
                    }
                    _ => self.say(e, true),
                },
                Err(e) => {
                    self.turn_error = Some(e.clone());
                    self.ai.has_failed = turn.entries.front().is_some_and(|entry| self.ai.turning.contains(entry));
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// False while it has to wait for a search.
    fn turn_next(&mut self, turn: &mut Turn) -> Result<bool, String> {
        let (entry, on) = (turn.entries[0], turn.on);
        let mut attempt = match turn.attempt.take() {
            Some(attempt) => attempt,
            None => {
                let is_on = self.scripts.iter().find(|s| s.entry == entry);
                let name = is_on.map_or_else(|| self.table.description(entry), |on| self.name_of(on));
                let mut attempt = match is_on {
                    // What it says now may no longer fit what it did.
                    Some(was) if !on => {
                        // One of its timers is at it. It gets a moment to finish.
                        if self.is_timer_running(was.number) {
                            return Ok(false);
                        }
                        let mut attempt = Attempt::new(name, &was.text, Section::Disable, was.traces.clone());
                        // Never a question, or it could stay on because of one.
                        (attempt.number, attempt.leave) = (was.number, Leave::Any);
                        attempt.assembled = was.assembled.clone();
                        attempt
                    }
                    None if self.kind(entry) == EntryKind::Group => {
                        match on {
                            true => self.active_groups.insert(entry),
                            false => self.active_groups.remove(&entry),
                        };
                        self.scripts_revision += 1;
                        return Ok(true);
                    }
                    None if on && self.kind(entry) != EntryKind::Script => {
                        return self.hold(entry).map(|()| {
                            self.scripts_revision += 1;
                            true
                        });
                    }
                    None if !on && self.kind(entry) != EntryKind::Script => {
                        self.frozen.remove(&entry);
                        self.scripts_revision += 1;
                        return Ok(true);
                    }
                    None if on => {
                        let text = self.table.value(entry, "AssemblerScript").unwrap_or_default();
                        Attempt::new(name, &text, Section::Enable, Traces::default())
                    }
                    _ => return Ok(true),
                };
                attempt.entry = Some(entry);
                attempt
            }
        };
        let done = self.go_on_with(&mut attempt, false).and_then(|done| {
            if let Some(done) = &done
                && !on
            {
                self.put_back_assembled(&mut attempt, done)?;
            }
            Ok(done)
        });
        let done = done.map_err(|e| {
            self.give_up(&mut attempt);
            let threads = attempt.script.as_ref().is_some_and(Script::starts_threads);
            if let Some(journal) = &mut attempt.journal {
                journal.has_threads |= threads;
            }
            let still = "It is still on. If trying again does not help, restarting the game gets rid of it";
            if on { format!("{}: {e}", attempt.name) } else { format!("{}: {e}. {still}", attempt.name) }
        })?;
        let Some(done) = done else {
            turn.attempt = Some(attempt);
            return Ok(false);
        };
        let assembled = attempt.journal.take().map(Journal::keep).unwrap_or_default();
        attempt.before = Before::default();
        for (name, at) in &attempt.work.names {
            match at {
                Some(at) => _ = self.registered.insert(name.clone(), *at),
                None => _ = self.registered.remove(name),
            }
        }
        if let Some(script) = &mut self.table_script {
            script.take_over(&mut attempt.work);
            self.names_revision += 1;
        }
        for name in done.unregistered {
            self.registered.remove(&name);
        }
        self.registered.extend(done.registered);
        let (name, text, number) = (attempt.name.clone(), attempt.text.clone(), attempt.number);
        self.say(format!("{name} is {}", if on { "on" } else { "off" }), false);
        if on {
            let leave = attempt.leave.clone();
            self.scripts.push(On { entry, number, name, text, traces: done.traces, assembled, leave });
        } else {
            self.end_timers(number);
            self.scripts.retain(|s| s.entry != entry);
        }
        self.scripts_revision += 1;
        Ok(true)
    }

    /// What its Lua had assembled into the game's code, and `[DISABLE]` left there.
    fn put_back_assembled(&mut self, attempt: &mut Attempt, done: &Outcome) -> Result<(), Mistake> {
        let assembled = match &mut attempt.journal {
            Some(journal) => &mut journal.assembled,
            None => &mut attempt.assembled,
        };
        let mut left = assembled.put_back(&*self.process()?)?;
        // `[DISABLE]` itself is about to be what is there.
        left.retain(|at| !done.writes.iter().any(|(to, old, _)| (*to..*to + old.len() as u64).contains(at)));
        if !left.is_empty() {
            let places = left.iter().take(5).map(|at| format!("{at:X}")).collect::<Vec<_>>().join(", ");
            let text = "something else has changed the code that its Lua had changed too, so that was left alone at";
            self.say(format!("{}: {text} {places}", attempt.name), false);
        }
        Ok(())
    }

    /// What the Lua of a script says, and an answer when it waited for another entry. None while it goes on.
    pub(crate) fn hear(&mut self, attempt: &mut Attempt) -> Result<Option<Ended>, Mistake> {
        let start = Instant::now();
        loop {
            let Some(blocks) = &mut attempt.blocks else { return Ok(None) };
            let is_answered = std::mem::take(&mut blocks.is_waiting);
            if is_answered {
                // At the front again: the other one is on or off, or failed.
                let _ = blocks.to.send(ToLua::Go(Box::new(self.seen(attempt.problem.take()))));
            }
            // Most go on with the next one right away. Without this each would take until the next look.
            let soon = if is_answered { Duration::from_millis(3) } else { Duration::ZERO };
            let wish = match blocks.from.result.recv_timeout(soon) {
                Ok(FromLua::Done(done)) => return Ok(Some((*done)?)),
                Ok(FromLua::Wish(wish)) => wish,
                Ok(FromLua::Show(shown)) => {
                    attempt.show_box(*shown);
                    return Ok(None);
                }
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => return Err("Lua stopped unexpectedly".into()),
            };
            blocks.is_waiting = true;
            match self.grant(attempt, *wish) {
                Ok(nested) => self.nested = nested,
                Err(problem) => attempt.problem = Some(problem),
            }
            if self.nested.is_some() || start.elapsed() > HOLD {
                return Ok(None);
            }
        }
    }

    /// Has the Lua of a script run. False while it does.
    fn fill_in(&mut self, attempt: &mut Attempt, check: bool) -> Result<bool, Mistake> {
        if attempt.script.is_some() {
            return Ok(true);
        }
        if attempt.question.is_some() {
            return Ok(false);
        }
        let draft = read(&attempt.text, attempt.section)?;
        if attempt.blocks.is_none() {
            let blocks = draft.blocks();
            let off =
                (attempt.section == Section::Enable).then(|| read(&attempt.text, Section::Disable).ok()).flatten();
            let later = off.map(|off| off.blocks()).unwrap_or_default();
            if blocks.is_empty() && later.is_empty() {
                attempt.script = Some(draft.fill(&[])?);
                return Ok(true);
            }
            self.process()?;
            // It may make what this one needs.
            if !check && self.is_table_script_starting() {
                return Ok(false);
            }
            let (names, pretend) = (attempt.work.names.clone(), attempt.work.pretend.clone());
            let work = Work { names, pretend, is_check: check, ..Work::default() };
            let (entry, name, section) = (attempt.entry, attempt.name.clone(), attempt.section);
            let is_free = self.consent.rule == LuaRule::Always;
            let leave = if is_free { Leave::Any } else { attempt.leave.clone() };
            let (extra, number, assembled) = (attempt.extra.clone(), attempt.number, attempt.assembled.clone());
            let timer = None;
            let job = Job { entry, name, section, blocks, later, work, leave, extra, number, assembled, timer };
            attempt.blocks = self.run_blocks(job)?;
            return Ok(false);
        }
        let Some(ended) = self.hear(attempt)? else { return Ok(false) };
        attempt.blocks = None;
        self.lua_is_home();
        let (mut texts, mut work) = match ended {
            Ended::Done { texts, work, journal, leave, changes, .. } => {
                (attempt.journal, attempt.leave) = (journal, leave);
                if !check {
                    // Names count once it is on or off, which is soon.
                    self.take_in(&mut attempt.before, Changes { names: HashMap::new(), ..*changes })?;
                }
                (texts, *work)
            }
            Ended::Asks(asked) => {
                self.give_up(attempt);
                self.ask(attempt, asked)?;
                return Ok(false);
            }
        };
        let name = if attempt.name.is_empty() { "Script" } else { &attempt.name };
        if attempt.is_console {
            attempt.said = std::mem::take(&mut work.said);
            // What it returns is for the user, not lines of the script.
            let blank = vec![String::new(); texts.len()];
            attempt.returned = std::mem::replace(&mut texts, blank);
        }
        for text in std::mem::take(&mut work.said) {
            self.say(format!("{name}: {text}"), false);
        }
        // Text that writes there, or reads from there, is not to fail in a check.
        attempt.traces.pretend(work.pretend.made.iter().copied());
        attempt.work = work;
        attempt.script = Some(draft.fill(&texts)?);
        Ok(true)
    }

    /// When a script needs a function that a script of the table makes, names that one.
    fn say_which(&self, mut mistake: Mistake) -> Mistake {
        let Some((_, rest)) = mistake.text.split_once("it needs ") else { return mistake };
        let Some((name, _)) = rest.split_once(", which neither").filter(|_| mistake.text.ends_with(OTHER)) else {
            return mistake;
        };
        let makes = |text: &str| {
            let after = |rest: &str, next: char| {
                rest.trim_start().strip_prefix(name).is_some_and(|r| r.trim_start().starts_with(next))
            };
            text.split("function ").skip(1).any(|rest| after(rest, '('))
                || text.lines().any(|line| after(line, '=') && line.contains("function"))
        };
        let scripts = self.table.all_entries().into_iter().filter(|e| self.kind(*e) == EntryKind::Script);
        let mut by = scripts.filter(|e| self.table.value(*e, "AssemblerScript").is_some_and(|text| makes(&text)));
        if let Some(entry) = by.next() {
            let first = format!(". Turn on \"{}\" first, which makes it", self.table.description(entry));
            mistake.text = mistake.text.replace(OTHER, &first);
        }
        mistake
    }

    /// Carries a script out, or starts the Lua or the search that it needs first. None while that runs.
    pub(crate) fn go_on_with(&mut self, attempt: &mut Attempt, check: bool) -> Result<Option<Outcome>, Mistake> {
        if !self.fill_in(attempt, check).map_err(|e| self.say_which(e))? {
            return Ok(None);
        }
        let Some(script) = &attempt.script else { return Ok(None) };
        if let Some(search) = &attempt.search {
            match search.result.try_recv() {
                Ok(found) => attempt.found.extend(found.map_err(|e| script.explain(e))?),
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err("the search stopped unexpectedly".into()),
            }
            attempt.search = None;
        }
        self.refresh_symbols();
        let process = self.process()?;
        let why = RefCell::new(None);
        let lookup = |name: &str| {
            let lower = name.to_lowercase();
            let named = attempt.work.names.get(&lower).copied().flatten();
            let known = named.or_else(|| self.registered.get(&lower).copied());
            let known = known.or_else(|| self.table_script.as_ref()?.name(&lower));
            let known = known.or_else(|| self.eval_ready(self.symbols.get(&lower)?, 1).ok());
            known.or_else(|| self.static_field(name, &why))
        };
        let no_address = |name: &str| {
            let why = RefCell::new(None);
            self.static_field(name, &why);
            why.into_inner()
        };
        let env = Env { process: &process, modules: &self.modules, lookup: &lookup, no_address: &no_address };
        let ran = run_script(&env, script, attempt.section, &attempt.traces, &attempt.found, check);
        let ran = ran.map_err(|e| match why.take() {
            // It knows more than that the name is unknown.
            Some(why) if e.text.contains("unknown") => Mistake { text: why, ..e },
            _ => e,
        });
        let searches = match ran? {
            Ran::Done(outcome) => return Ok(Some(outcome)),
            Ran::Search(searches) => searches,
        };
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (send, result) = channel();
        attempt.search = Some(Running { result, progress });
        std::thread::spawn(move || _ = send.send(search(&process, &searches, &shared)));
        Ok(None)
    }

    /// Goes through both parts of a script without changing the game. `self.check` says how it went.
    pub(crate) fn check_script(&mut self, text: String, entry: Option<NodeId>) {
        let mut attempt = Attempt::new(String::new(), &text, Section::Enable, Traces::default());
        attempt.entry = entry;
        self.check =
            Some(ScriptCheck { text, result: None, attempt: Some(attempt), on: 0, has_lua: false, writes_lua: false });
        self.go_on_checking();
    }

    pub(crate) fn check_lua(&mut self, text: String) {
        let good = || "No mistakes in how it is written. It was not run.".to_string();
        let result = Some(read_through(&text).map(|()| good()));
        self.check = Some(ScriptCheck { text, result, attempt: None, on: 0, has_lua: true, writes_lua: false });
    }

    fn go_on_checking(&mut self) {
        let Some(mut check) = self.check.take() else { return };
        while let Some(attempt) = &mut check.attempt {
            let is_on = attempt.section == Section::Enable;
            let done = match self.go_on_with(attempt, true) {
                Ok(None) => break,
                Ok(Some(done)) => done,
                Err(mut e) => {
                    if e.line.is_none() && !is_on {
                        e.text = format!("in [DISABLE], {}", e.text);
                    }
                    check.result = Some(Err(e));
                    check.attempt = None;
                    break;
                }
            };
            let by_lua = std::mem::take(&mut attempt.work.pretend.written);
            check.writes_lua |= by_lua > 0;
            check.has_lua |= attempt.script.as_ref().is_some_and(|s| s.has_lua());
            if is_on {
                check.on = done.written + by_lua;
                let work = std::mem::take(&mut attempt.work);
                // While it is off, the game's code is not what `[DISABLE]` would find.
                let mut off = Attempt::new(String::new(), &check.text, Section::Disable, done.traces);
                (off.work, off.entry) = (work, attempt.entry);
                check.attempt = Some(off);
            } else {
                let off = done.written + by_lua;
                let mut text = format!("No mistakes found. On writes {} bytes, off writes {off}.", check.on);
                if check.has_lua {
                    text += " Its Lua knows that this is only a check, and may do more when it is turned on.";
                }
                if check.writes_lua {
                    text += " It writes to the game itself, which is asked about first unless you chose otherwise.";
                }
                check.result = Some(Ok(text));
                check.attempt = None;
            }
        }
        self.check = Some(check);
    }
}
