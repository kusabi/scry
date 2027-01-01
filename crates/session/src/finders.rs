//! What leads to a value: the code that uses it while the game runs, and pointers.

use crate::{EntryChange, Session, StartSearch, Way};
use scry_core::moment::operand;
use scry_core::origin::Why;
use scry_core::watch::{Access, Flow, SLOTS, Watch, Watcher, slots_for};
use scry_table::{NodeId, Place};
use std::sync::Arc;

/// A value whose use by the game's code is or was watched.
pub struct Watching {
    pub id: u64,
    /// What the value is called.
    pub name: String,
    pub watch: Arc<Watch>,
    /// For what calls a function: what its start follows from, when that is only a guess.
    pub guess: Option<Why>,
    /// The user was told that it has turned itself off.
    pub(crate) told: bool,
}

/// All watches since the game was attached to.
#[derive(Default)]
pub struct Watches {
    pub all: Vec<Watching>,
    /// The one started last.
    pub latest: Option<u64>,
    /// A function whose callers are to be watched, once it is known where it starts.
    pub(crate) awaited: Option<StartSearch>,
    /// Of breakpoints too.
    count: u64,
    /// Only while something is watched, or the game is stopped.
    pub(crate) watcher: Option<Watcher>,
}

impl Watches {
    pub fn find(&self, id: u64) -> Option<&Watching> {
        self.all.iter().find(|w| w.id == id)
    }

    /// Slots of the processor in use, of [`SLOTS`].
    pub fn used(&self) -> usize {
        self.watcher.as_ref().map_or(0, Watcher::used)
    }

    /// The debugger, while there is one.
    pub fn watcher(&self) -> Option<&Watcher> {
        self.watcher.as_ref()
    }

    /// What each place of the processor is used for.
    pub fn placed(&self) -> [Option<Arc<Watch>>; SLOTS] {
        self.watcher.as_ref().map(Watcher::placed).unwrap_or_default()
    }

    pub(crate) fn new_id(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// Whether a watch is still to come: it looks for the start of a function.
    pub fn is_awaiting(&self) -> bool {
        self.awaited.is_some()
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|w| w.watch.is_running()).count()
    }

    /// Whether so many bytes at an address can be watched besides what is watched now.
    pub fn has_room(&self, address: u64, size: usize, pointer_size: usize) -> bool {
        self.used() + slots_for(address, size, pointer_size) <= SLOTS
    }

    /// Lets go of the game when nothing is watched any more.
    pub(crate) fn settle(&mut self) {
        let is_idle = |w: &Watcher| w.is_idle() && matches!(w.flow(), Flow::Runs);
        if self.watcher.as_ref().is_some_and(|w| is_idle(w) || !w.is_running()) {
            self.watcher = None;
        }
    }
}

impl Session {
    pub(crate) fn watch(&mut self, address: u64, size: usize, access: Access, name: String) -> Result<(), String> {
        let process = self.process()?;
        let pointer_size = process.pointer_size();
        if access == Access::Code && operand(&*process, address, process.is_64).is_none() {
            return Err("this instruction uses no memory, or only the stack".into());
        }
        // Asking for the same once more goes on with the one there is.
        let same = |w: &&Watching| w.watch.address == address && w.watch.access == access;
        if let Some(id) = self.watches.all.iter().find(same).map(|w| w.id) {
            return self.resume_watch(id);
        }
        let watch = Watch::new(address, size, access, pointer_size);
        self.run_watch(&watch)?;
        let id = self.watches.new_id();
        self.watches.all.push(Watching { id, name, watch, guess: None, told: false });
        self.watches.latest = Some(id);
        Ok(())
    }

    pub(crate) fn start_watcher(&mut self) -> Result<&Watcher, String> {
        let process = self.process()?;
        // A debugger that ended by itself is of no use.
        self.watches.settle();
        if self.watches.watcher.is_none() {
            let watcher = Watcher::start_with(process, self.debugger)?;
            self.watches.watcher = Some(watcher);
        }
        self.watches.watcher.as_ref().ok_or_else(|| "the debugger did not start".into())
    }

    pub(crate) fn run_watch(&mut self, watch: &Arc<Watch>) -> Result<(), String> {
        let done = self.start_watcher()?.add(watch);
        self.watches.settle();
        done
    }

    pub(crate) fn resume_watch(&mut self, id: u64) -> Result<(), String> {
        let watch = self.watches.find(id).ok_or("this watch is gone")?.watch.clone();
        self.run_watch(&watch)?;
        self.watches.latest = Some(id);
        self.watches.all.iter_mut().filter(|w| w.id == id).for_each(|w| w.told = false);
        Ok(())
    }

    pub(crate) fn stop_watch(&mut self, id: u64) {
        if let (Some(watching), Some(watcher)) = (self.watches.find(id), &self.watches.watcher) {
            watcher.remove(&watching.watch);
        }
        self.watches.settle();
    }

    pub(crate) fn remove_watch(&mut self, id: u64) {
        self.stop_watch(id);
        self.watches.all.retain(|w| w.id != id);
    }

    pub(crate) fn add_pointer(&mut self, like: EntryChange, way: &Way) {
        let before = self.table.revision();
        let offsets = way.offsets.iter().map(|o| format!("{o:X}")).collect();
        let change = EntryChange { address: way.address(), offsets, ..like };
        let new = self.table.edit(|e| {
            let new = e.add_entry(Place::Inside(None), &change.description);
            // Without a type it would count as a group.
            e.set(new, "VariableType", Some("4 Bytes"));
            new
        });
        self.edit_entry(new, change);
        self.table.join_since(before);
    }

    /// Where the last pointer on the way to an entry is. None without pointers.
    pub fn last_pointer(&mut self, entry: NodeId) -> Option<u64> {
        let mut change = self.entry_change(entry);
        change.offsets.pop()?;
        self.place_of(entry, &change).ok()
    }
}
