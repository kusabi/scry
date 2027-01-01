//! Scripts that change the game's code, written by themselves: `scry_core::change` in the background, and
//! whether a name is still free.

use crate::{Running, Session};
use scry_core::change::{By, Game, ROOM, Site, bad_name, look, names};
use scry_core::scan::Progress;
use scry_table::NodeId;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{TryRecvError, channel};

/// A look at a piece of code, to write a script for it.
pub struct Study {
    pub address: u64,
    pub by: By,
    /// What the game was like then.
    pub process_revision: u64,
    /// None while it still searches.
    pub result: Option<Result<Site, String>>,
    running: Option<Running<Result<Site, String>>>,
}

impl Drop for Study {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
}

/// Whether a script gives this name to a place for everyone. In Lua too, which does so with the same word.
fn registers(text: &str, name: &str) -> bool {
    let text = text.to_lowercase();
    let after = text.match_indices("registersymbol").map(|(at, word)| &text[at + word.len()..]);
    let mut inner = after.filter_map(|rest| rest.trim_start().strip_prefix('(')?.split(')').next());
    inner.any(|inner| words(inner).any(|word| word == name))
}

impl Session {
    /// `self.study` has the answer after a while.
    pub(crate) fn study_code(&mut self, address: u64, by: By) -> Result<(), String> {
        let process = self.process()?;
        let progress = Arc::new(Progress::default());
        let (shared, modules) = (progress.clone(), self.modules.clone());
        let (send, result) = channel();
        let running = Some(Running { result, progress });
        self.study = Some(Study { address, by, process_revision: self.process_revision, result: None, running });
        std::thread::spawn(move || {
            let regions = process.regions();
            // The bytes that were there lie beside the new code.
            let has_room = |at| process.has_room(2 * ROOM, at);
            let game =
                Game { memory: &*process, modules, regions: &regions, is_64: process.is_64, has_room: &has_room };
            _ = send.send(look(&game, address, by, None, &shared));
        });
        Ok(())
    }

    pub(crate) fn poll_study(&mut self) {
        let Some(study) = &mut self.study else { return };
        let Some(running) = &study.running else { return };
        study.result = match running.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Some(Err("the search stopped unexpectedly".into())),
        };
        study.running = None;
    }

    /// Why a script cannot have this symbol: two that share one put bytes back in each other's place. `own` is the
    /// script that it is for, with its text as it is now.
    pub fn name_problem(&mut self, name: &str, own: Option<(NodeId, &str)>) -> Option<String> {
        if let Some(why) = bad_name(name) {
            return Some(why.into());
        }
        let all = names(&name.to_lowercase());
        let scripts = self.table.all_entries().into_iter().filter(|e| own.is_none_or(|own| own.0 != *e));
        let user = scripts.into_iter().find(|entry| {
            let text = self.table.value(*entry, "AssemblerScript");
            text.is_some_and(|text| all.iter().any(|name| registers(&text, name)))
        });
        if let Some(user) = user {
            return Some(format!("\"{}\" in the table uses this name already", self.table.description(user)));
        }
        if own.is_some_and(|own| words(&own.1.to_lowercase()).any(|word| all.iter().any(|name| name == word))) {
            return Some("this script uses that name already".into());
        }
        let known = all.iter().find(|name| self.eval(name).is_ok())?;
        Some(format!("{known} means something else already"))
    }

    /// The name if it is free, or one like it.
    pub fn free_name(&mut self, name: &str, own: Option<(NodeId, &str)>) -> String {
        let more = (2..100).map(|n| format!("{name}_{n}"));
        let mut all = std::iter::once(name.to_string()).chain(more);
        all.find(|name| self.name_problem(name, own).is_none()).unwrap_or(name.into())
    }
}
