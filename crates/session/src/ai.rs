//! What an AI may do here, and what it did.
//!
//! The server (`crates/mcp`) only carries words. Whether something may be done is decided in here, with the session
//! locked, so that a level the user lowers counts for the very next thing. Whatever is not in `needs` is only for the
//! user, new actions too until someone puts them there: attaching, opening and saving tables, answers to questions,
//! the table's Lua, the collector.

use crate::{Action, EntryChange, EntryKind, Session};
use scry_core::watch::Access;
use scry_table::{NodeId, Place, Table};
use std::any::Any;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// How far the user trusts it. Each includes the one before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum AiLevel {
    /// Read, scan and watch.
    #[default]
    Look,
    /// Also entries, names, comments, types and scripts.
    Table,
    /// Also write memory, turn cheats on, pause, breakpoints and speed.
    Game,
}

impl AiLevel {
    pub const ALL: [AiLevel; 3] = [AiLevel::Look, AiLevel::Table, AiLevel::Game];

    /// Used in the settings file: do not change.
    pub fn id(self) -> &'static str {
        match self {
            AiLevel::Look => "look",
            AiLevel::Table => "table",
            AiLevel::Game => "game",
        }
    }

    /// The least when the text is something else.
    pub fn of(id: &str) -> Self {
        Self::ALL.into_iter().find(|level| level.id() == id).unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        match self {
            AiLevel::Look => "Look",
            AiLevel::Table => "Edit the table",
            AiLevel::Game => "Change the game",
        }
    }
}

/// Something the AI did or was refused.
pub struct Deed {
    pub text: String,
    /// Why it was not done.
    pub problem: Option<String>,
    pub at: Instant,
    /// How often in a row.
    pub count: u32,
}

const MOST_DEEDS: usize = 200;
/// It only asks now and then: this long after the last time it counts as gone.
const GONE: Duration = Duration::from_secs(300);
/// More at once is no value.
const MOST_WRITTEN: usize = 64 << 10;

#[derive(Default)]
pub struct AiAccess {
    pub level: AiLevel,
    /// Ends the server when it is dropped. None: no AI gets in.
    server: Option<Box<dyn Any + Send>>,
    asked: Option<Instant>,
    /// The latest last.
    pub deeds: VecDeque<Deed>,
    /// Goes up with another table: its entries have the same numbers.
    pub(crate) tables: u64,
    /// The table and game it knows about.
    known: Option<(u64, Option<u32>)>,
    /// The table's revision before and after each of its edits.
    edits: Vec<(u64, u64)>,
    /// Entries that it turns on or off, until that is done.
    pub(crate) turning: HashSet<NodeId>,
    /// The turn that failed last was one of those.
    pub(crate) has_failed: bool,
    watches: HashSet<u64>,
    breakpoints: HashSet<u64>,
}

impl AiAccess {
    pub fn is_open(&self) -> bool {
        self.server.is_some()
    }

    pub fn open(&mut self, server: Box<dyn Any + Send>) {
        self.known = None;
        self.server = Some(server);
    }

    /// What it turned on stays, in sight in the table as if the user had done it.
    pub fn close(&mut self) {
        self.server = None;
        self.asked = None;
    }

    /// How long ago it last asked for something. None when no AI uses scry.
    pub fn seen(&self) -> Option<Duration> {
        self.asked.filter(|_| self.is_open()).map(|at| at.elapsed()).filter(|ago| *ago < GONE)
    }
}

/// None: only the user may.
fn needs(action: &Action) -> Option<AiLevel> {
    use Action as A;
    Some(match action {
        A::FirstScan(..) | A::NextScan(_) | A::NewScan | A::UndoScan | A::CancelScan => AiLevel::Look,
        A::FindReferences(_) | A::StopWatch(_) => AiLevel::Look,
        // On code it may change the game's code.
        A::Watch { access, .. } if !access.is_code() => AiLevel::Look,

        A::AddAddress { .. } | A::AddGroup { .. } | A::AddWrittenScript { .. } => AiLevel::Table,
        A::RemoveEntries(_) | A::MoveEntry { .. } | A::EditEntry { .. } => AiLevel::Table,
        A::SetComment { .. } | A::AddStructure { .. } | A::EditField { .. } | A::RemoveField(_) => AiLevel::Table,
        A::Undo | A::CheckScript { .. } => AiLevel::Table,

        A::SetValue { .. } | A::Freeze { .. } | A::WriteMemory { .. } | A::SetSpeed(_) => AiLevel::Game,
        A::AddBreakpoint { .. } | A::RemoveBreakpoint(_) => AiLevel::Game,
        A::Pause | A::Continue | A::Step(_) => AiLevel::Game,

        // Only of the table: `keep_held` tries it out first.
        A::Together(all) if all.iter().all(|a| needs(a) == Some(AiLevel::Table)) => AiLevel::Table,
        _ => return None,
    })
}

/// Whether anything is there to turn a script off with.
fn has_off(script: &str) -> bool {
    let lines = script.lines().map(str::trim);
    let after = lines.skip_while(|line| !line.eq_ignore_ascii_case("[DISABLE]")).skip(1);
    after.take_while(|line| !line.eq_ignore_ascii_case("[ENABLE]")).any(|line| {
        let is_blank = line.is_empty() || line.starts_with("//") || line.starts_with("--");
        !is_blank && !(line.starts_with('{') && line.ends_with('}'))
    })
}

impl Session {
    /// Whether the AI may do things of this level now. Why not is for the AI to tell the user.
    pub fn ai_may(&self, needs: AiLevel) -> Result<(), String> {
        if !self.ai.is_open() {
            return Err("AI access was turned off in Scry".into());
        }
        if self.ai.level < needs {
            return Err(format!(
                "refused: the user has set AI access to \"{}\", and this needs \"{}\". Only the user can change \
                 that, in Scry: Edit > Settings > AI access. Tell them, and do not try to get around it",
                self.ai.level.name(),
                needs.name()
            ));
        }
        Ok(())
    }

    /// The AI is about to use what it knows. When `looks`, it learns what is open now.
    pub fn ai_knows(&mut self, looks: bool) -> Result<(), String> {
        self.ai.asked = Some(Instant::now());
        let now = Some((self.ai.tables, self.process.as_ref().map(|p| p.pid)));
        if looks {
            self.ai.known = now;
        } else if self.ai.known != now {
            return Err("another table or game is open than when you last looked, so ids and addresses from before \
                        mean something else. Call `status` first"
                .into());
        }
        Ok(())
    }

    /// Lists what the AI did, for the user.
    pub fn ai_did(&mut self, text: String, problem: Option<String>) {
        if let Some(last) = self.ai.deeds.back_mut().filter(|d| d.text == text && d.problem == problem) {
            (last.count, last.at) = (last.count + 1, Instant::now());
            return;
        }
        self.ai.deeds.push_back(Deed { text, problem, at: Instant::now(), count: 1 });
        if self.ai.deeds.len() > MOST_DEEDS {
            self.ai.deeds.pop_front();
        }
    }

    /// The only way for the AI to change anything.
    pub fn apply_for_ai(&mut self, action: Action) -> Result<(), String> {
        let needs = needs(&action).ok_or("refused: only the user can do this, in Scry itself")?;
        self.ai_may(needs)?;
        self.ai_guard(&action)?;
        let before = self.table.revision();
        let is_undo = matches!(action, Action::Undo);
        let is_scan = matches!(action, Action::FirstScan(..) | Action::NextScan(_));
        let count = |s: &Session| (s.watches.all.len(), s.breakpoints.all.len());
        let had = count(self);
        if needs == AiLevel::Table && !self.frozen.is_empty() {
            self.keep_held(&action)?;
        }
        if let Action::Freeze { entry, .. } = action {
            self.ai.turning.insert(entry);
        }
        let done = self.apply(action);
        self.ai_forget_turned();
        done?;
        if is_scan {
            self.scan.is_ai = true;
        }
        let has = count(self);
        if has.0 > had.0 {
            self.ai.watches.extend(self.watches.all.last().map(|w| w.id));
        }
        if has.1 > had.1 {
            self.ai.breakpoints.extend(self.breakpoints.all.last().map(|b| b.id));
        }
        if is_undo {
            self.ai.edits.pop();
        } else if self.table.revision() != before {
            self.ai.edits.push((before, self.table.revision()));
        }
        Ok(())
    }

    /// Those that are done are the user's again.
    pub(crate) fn ai_forget_turned(&mut self) {
        if !self.ai.turning.is_empty() {
            let mut turning = std::mem::take(&mut self.ai.turning);
            turning.retain(|entry| self.turning(*entry).is_some());
            self.ai.turning = turning;
        }
    }

    /// What its level allows, but would take something from the user or leave a cheat on for good.
    fn ai_guard(&mut self, action: &Action) -> Result<(), String> {
        match action {
            Action::Together(all) => all.iter().try_for_each(|action| self.ai_guard(action))?,
            Action::FirstScan(..) | Action::NextScan(_) | Action::NewScan | Action::UndoScan | Action::CancelScan => {
                let is_there = self.scan.results.is_some() || self.scan.running.is_some();
                if is_there && !self.scan.is_ai {
                    return Err("the scan in Scry is the user's own, and there is only one. Ask them to press \
                                New in the scan panel when it may go"
                        .into());
                }
            }
            Action::StopWatch(id) if !self.ai.watches.contains(id) => {
                return Err("you did not start this watch: only the user can stop it".into());
            }
            Action::RemoveBreakpoint(id) if !self.ai.breakpoints.contains(id) => {
                return Err("you did not make this breakpoint: only the user can remove it".into());
            }
            Action::RemoveEntries(entries) => self.ai_guard_removal(entries)?,
            Action::Undo => {
                if self.ai.edits.last().is_none_or(|edit| edit.1 != self.table.revision()) {
                    return Err("the last change to the table is not yours, so it is not yours to undo".into());
                }
                if let Some((_, name)) = self.would_lose(action).first() {
                    return Err(format!("{name} is on, and could not be turned off afterwards: turn it off first"));
                }
                let next = self.table.before();
                if self.frozen.keys().any(|entry| next.is_some_and(|next| !next.attached(*entry))) {
                    return Err("an entry that this takes away is held: let go of it first".into());
                }
            }
            Action::WriteMemory { address, bytes } => self.ai_guard_write(*address, bytes.len())?,
            Action::SetValue { entry, .. } => {
                let EntryKind::Value(kind, _) = self.kind(*entry) else { return Err("this has no value".into()) };
                let address = self.address(*entry)?;
                self.ai_guard_write(address, kind.size())?;
            }
            Action::Freeze { entry, on: true } if self.kind(*entry) == EntryKind::Script => {
                let text = self.table.value(*entry, "AssemblerScript").unwrap_or_default();
                if !self.is_active(*entry) && !has_off(&text) {
                    return Err(
                        "its [DISABLE] part is empty, so nothing could turn it off again. Write that first".into()
                    );
                }
            }
            // That is how its hotkeys and what it turns on get in: only the user sets those.
            Action::EditEntry { entry, change } if change.hotkeys != self.table.hotkeys(*entry) => {
                return Err("only the user can change hotkeys".into());
            }
            _ => {}
        }
        Ok(())
    }

    fn ai_guard_removal(&self, entries: &[NodeId]) -> Result<(), String> {
        let doc = self.table.doc();
        for entry in self.table.all_entries() {
            if entries.iter().any(|gone| doc.is_inside(entry, *gone))
                && (self.is_active(entry) || self.turning(entry).is_some())
            {
                let name = self.table.description(entry);
                return Err(format!("{name} is on: turn it off first, or there is no way to turn it off any more"));
            }
        }
        Ok(())
    }

    /// Code is changed by scripts, which can be turned off.
    fn ai_guard_write(&self, address: u64, len: usize) -> Result<(), String> {
        if len == 0 || len > MOST_WRITTEN {
            return Err(format!("from 1 to {MOST_WRITTEN} bytes can be written at once"));
        }
        let end = address.saturating_add(len as u64);
        let regions = self.process()?.regions();
        if regions.iter().any(|r| r.executable && r.base < end && address < r.base + r.size) {
            return Err("this is code of the game. Code is only changed by a script with [ENABLE] and [DISABLE], so \
                        that the user can turn it off: `add_script`, then `set_active`"
                .into());
        }
        Ok(())
    }

    /// Refuses an edit after which a held value would be let go, or written to another place: that changes the game.
    /// Tried on a copy, or the refused edit would stay behind as a step to redo.
    fn keep_held(&mut self, action: &Action) -> Result<(), String> {
        // The guard has looked at what an undo takes away.
        if matches!(action, Action::Undo | Action::CheckScript { .. }) {
            return Ok(());
        }
        let held: Vec<NodeId> = self.frozen.keys().copied().collect();
        let places = |s: &mut Session| held.iter().map(|e| s.address(*e).ok()).collect::<Vec<_>>();
        let (before, frozen) = (places(self), self.frozen.clone());
        let trial: Table = self.table.copy();
        let table = std::mem::replace(&mut self.table, trial);
        let done = self.apply(action.clone());
        let after = places(self);
        let is_same = before == after && self.frozen.len() == frozen.len();
        (self.table, self.frozen, self.symbols_revision) = (table, frozen, None);
        done?;
        if is_same { Ok(()) } else { Err("a value that is held would be let go or move: let go of it first".into()) }
    }

    /// Adds an entry at the end of `inside`, as one step to undo with what `fill` still changes in it.
    pub fn ai_add(
        &mut self,
        add: impl FnOnce(Place) -> Action,
        inside: Option<NodeId>,
        fill: impl FnOnce(&mut EntryChange),
    ) -> Result<NodeId, String> {
        let before = self.table.revision();
        self.apply_for_ai(add(Place::Inside(inside)))?;
        let entry = self.table.entries(inside).pop().ok_or("it was not added")?;
        let mut change = self.entry_change(entry);
        fill(&mut change);
        self.apply_for_ai(Action::EditEntry { entry, change: Box::new(change) })?;
        self.table.join_since(before);
        self.ai.edits.retain(|edit| edit.0 != before && edit.1 != self.table.revision());
        self.ai.edits.push((before, self.table.revision()));
        Ok(entry)
    }

    /// Finds the code that uses a value. The number of the watch.
    pub fn ai_watch(&mut self, address: u64, size: usize, access: Access, name: String) -> Result<u64, String> {
        self.apply_for_ai(Action::Watch { address, size, access, name })?;
        self.watches.latest.ok_or_else(|| "the watch did not start".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_needs_a_way_off() {
        assert!(has_off("[ENABLE]\nalloc(a,8)\n[DISABLE]\ndealloc(a)"));
        assert!(has_off("[enable]\n[disable]\n{$lua}\nprint(1)"));
        for text in
            ["[ENABLE]\nx:\n", "[ENABLE]\nx:\n[DISABLE]\n\n// later\n", "[DISABLE]\n[ENABLE]\nx:", "[DISABLE]\n{$asm}"]
        {
            assert!(!has_off(text), "{text}");
        }
    }
}
