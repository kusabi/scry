//! Unsaved changes, kept in a folder of their own in case Scry ends before they are saved, and offered at the next
//! start. The table's own file is only ever written by Save.
//!
//! Each running Scry has one copy, `<name>.json`, and holds a lock on `<name>.lock` while it lives: a copy whose
//! lock is free is of one that is gone. It is here and not in the window so that the live swap keeps the lock.

use crate::Session;
use scry_table::Table;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// At most so often the copy is written while one types.
const EVERY: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Copy {
    /// The table's file. None for a new table.
    path: Option<PathBuf>,
    /// That file as Scry last read or wrote it, so that Save still asks when somebody else wrote it since.
    on_disk: Option<String>,
    /// Whether the table has changes, or only the drafts do.
    changed: bool,
    table: String,
    /// What was typed and not yet put into the table. Empty: nothing. Only the window knows what is in it.
    drafts: String,
}

/// The files of one copy. The lock is held as long as this lives.
struct Slot {
    folder: PathBuf,
    name: String,
    _lock: File,
}

impl Slot {
    /// None when a running Scry has it.
    fn lock(folder: &Path, name: &str) -> Option<Slot> {
        let file = folder.join(format!("{name}.lock"));
        let lock = File::options().create(true).truncate(false).write(true).open(file).ok()?;
        lock.try_lock().ok()?;
        Some(Slot { folder: folder.into(), name: name.into(), _lock: lock })
    }

    fn file(&self, ending: &str) -> PathBuf {
        self.folder.join(format!("{}.{ending}", self.name))
    }

    /// Next to it first, so that ending in the middle leaves the one before.
    fn write(&self, copy: &Copy) -> std::io::Result<()> {
        let temp = self.file("writing");
        let mut file = File::create(&temp)?;
        file.write_all(&serde_json::to_vec(copy)?)?;
        file.sync_all()?;
        std::fs::rename(temp, self.file("json"))
    }

    fn read(&self) -> Option<Copy> {
        serde_json::from_slice(&std::fs::read(self.file("json")).ok()?).ok()
    }

    fn remove(self) {
        let lock = self.file("lock");
        let _ = std::fs::remove_file(self.file("json"));
        let _ = std::fs::remove_file(self.file("writing"));
        drop(self);
        let _ = std::fs::remove_file(lock);
    }
}

/// A copy of a Scry that is gone.
pub struct Found {
    /// What `Action::RestoreRecovery` and `Action::DiscardRecovery` take.
    pub name: String,
    /// The table's file. None for a new table.
    pub path: Option<PathBuf>,
    pub written: SystemTime,
    /// As they were given to `keep_recovery`.
    pub drafts: String,
}

#[derive(Default)]
pub(crate) struct Recovery {
    folder: Option<PathBuf>,
    own: Option<Slot>,
    /// Those still to be asked about, the next one last.
    found: Vec<(Found, Slot)>,
    /// Revision, file and drafts of what was written last.
    written: Option<(u64, Option<PathBuf>, String)>,
    looked: Option<Instant>,
    /// That it cannot be written has been said.
    has_failed: bool,
}

impl Session {
    /// From now on copies are kept in this folder, and those left there are offered. Only the first call counts.
    pub fn start_recovery(&mut self, folder: PathBuf) {
        if self.recovery.folder.is_some() {
            return;
        }
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|f| f.path());
        for file in files.filter(|f| f.extension().is_some_and(|e| e == "json")) {
            let Some(name) = file.file_stem().and_then(|n| n.to_str()) else { continue };
            let Some(slot) = Slot::lock(&folder, name) else { continue };
            // One that cannot be read stays where it is.
            let Some(copy) = slot.read() else {
                self.warn(format!("Unsaved changes in {} cannot be read", file.display()));
                continue;
            };
            let file_has_it = || {
                let file = copy.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
                copy.drafts.is_empty() && file.is_some_and(|file| file == copy.table)
            };
            if file_has_it() {
                slot.remove();
                continue;
            }
            let written = std::fs::metadata(&file).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
            let found = Found { name: name.into(), path: copy.path, written, drafts: copy.drafts };
            self.recovery.found.push((found, slot));
        }
        // The latest is asked about first.
        self.recovery.found.sort_by_key(|(found, _)| found.written);
        // Of those that are the same to the byte, only the latest is kept: asked about one after the other, they
        // look like a question that does not go away.
        let mut seen = HashSet::new();
        for at in (0..self.recovery.found.len()).rev() {
            if std::fs::read(self.recovery.found[at].1.file("json")).is_ok_and(|bytes| !seen.insert(bytes)) {
                self.recovery.found.remove(at).1.remove();
            }
        }
        self.recovery.folder = Some(folder);
    }

    /// The one to ask about now.
    pub fn recovery_found(&self) -> Option<&Found> {
        self.recovery.found.last().map(|(found, _)| found)
    }

    /// How many are asked about after that one.
    pub fn recovery_more(&self) -> usize {
        self.recovery.found.len().saturating_sub(1)
    }

    /// Not now: it stays, and is offered at the next start.
    pub fn put_off_recovery(&mut self) {
        self.recovery.found.pop();
    }

    /// Writes the copy when something is unsaved, and removes it when nothing is. To be called after anything may
    /// have changed. `drafts` is asked for what is typed outside the table, only when `has_drafts`. Returns when it
    /// wants to be called again, even if nothing happens.
    pub fn keep_recovery(&mut self, has_drafts: bool, drafts: impl FnOnce(&Session) -> String) -> Option<Duration> {
        self.recovery.folder.as_ref()?;
        if !self.table.is_changed() && !has_drafts {
            self.drop_recovery();
            return None;
        }
        if let Some(left) = self.recovery.looked.and_then(|at| EVERY.checked_sub(at.elapsed())) {
            return Some(left);
        }
        self.recovery.looked = Some(Instant::now());
        let drafts = if has_drafts { drafts(self) } else { String::new() };
        let now = (self.table.revision(), self.table.path.clone(), drafts);
        if self.recovery.written.as_ref() != Some(&now) {
            match self.write_recovery(now.2.clone()) {
                Ok(()) => self.recovery.written = Some(now),
                Err(e) if !self.recovery.has_failed => {
                    self.recovery.has_failed = true;
                    self.warn(format!("Unsaved changes are not kept for after a crash: {e}"));
                }
                Err(_) => {}
            }
        }
        Some(EVERY)
    }

    fn write_recovery(&mut self, drafts: String) -> std::io::Result<()> {
        let Some(folder) = self.recovery.folder.clone() else { return Ok(()) };
        if self.recovery.own.is_none() {
            std::fs::create_dir_all(&folder)?;
            let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let name = format!("{time}-{}", std::process::id());
            let slot = Slot::lock(&folder, &name).ok_or_else(|| std::io::Error::other("the folder is not usable"))?;
            self.recovery.own = Some(slot);
        }
        let copy = Copy {
            path: self.table.path.clone(),
            on_disk: self.on_disk.clone(),
            changed: self.table.is_changed(),
            table: self.table.to_xml(),
            drafts,
        };
        self.recovery.own.as_ref().map_or(Ok(()), |slot| slot.write(&copy))
    }

    /// The changes are saved, or the user does not want them.
    pub fn drop_recovery(&mut self) {
        if let Some(slot) = self.recovery.own.take() {
            slot.remove();
        }
        self.recovery.written = None;
        self.recovery.looked = None;
    }

    pub(crate) fn discard_recovery(&mut self, name: &str) {
        if let Some(at) = self.recovery.found.iter().position(|(found, _)| found.name == name) {
            self.recovery.found.remove(at).1.remove();
        }
    }

    /// The table as it was, unsaved. Its copy becomes ours, so that it is never nowhere.
    pub(crate) fn restore_recovery(&mut self, name: &str) -> Result<(), String> {
        let at = self.recovery.found.iter().position(|(found, _)| found.name == name);
        let at = at.ok_or("there is nothing to restore")?;
        let copy = self.recovery.found[at].1.read().ok_or("the unsaved changes cannot be read")?;
        let mut table = Table::parse(&copy.table).map_err(|e| format!("the unsaved changes: {e}"))?;
        table.path = copy.path;
        if copy.changed {
            table.mark_unsaved();
        }
        self.drop_recovery();
        self.recovery.own = Some(self.recovery.found.remove(at).1);
        self.use_table(table, copy.on_disk);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_that_are_the_same_are_asked_about_once() {
        let folder = std::env::temp_dir().join(format!("scry-same-copies-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, table) in [("a", "one"), ("b", "one"), ("c", "two")] {
            let copy = Copy { path: None, on_disk: None, changed: true, table: table.into(), drafts: String::new() };
            Slot::lock(&folder, name).unwrap().write(&copy).unwrap();
        }
        let mut s = Session::default();
        s.start_recovery(folder.clone());
        assert_eq!((s.recovery_found().is_some(), s.recovery_more()), (true, 1));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4, "two copies and their locks");
        drop(s);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
