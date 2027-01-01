//! Watches what calls a function while the game runs: from which first line on, and when it has to end.

use crate::{Session, StartSearch, Watching};
use scry_core::origin::Why;
use scry_core::watch::{Access, Watch};

impl Session {
    /// For the function around a line. Where the program does not say where that starts, it begins once that is found.
    pub(crate) fn watch_callers(&mut self, line: u64, start: Option<u64>) -> Result<(), String> {
        let process = self.process()?;
        self.watches.awaited = None;
        if let Some(start) = start {
            return self.watch_start(start, None);
        }
        self.watches.awaited =
            Some(StartSearch::begin(process, self.modules.clone(), self.metadata.compiled.clone(), line));
        Ok(())
    }

    fn watch_start(&mut self, address: u64, guess: Option<Why>) -> Result<(), String> {
        let same = |w: &&Watching| w.watch.address == address && w.watch.access == Access::Callers;
        if let Some(id) = self.watches.all.iter().find(same).map(|w| w.id) {
            return self.resume_watch(id);
        }
        let watch = Watch::new(address, 1, Access::Callers, self.process()?.pointer_size());
        self.run_watch(&watch)?;
        let id = self.watches.new_id();
        let name = self.place(address);
        self.watches.all.push(Watching { id, name, watch, guess, told: false });
        self.watches.latest = Some(id);
        Ok(())
    }

    /// Begins once the start is known, and says it when one has turned itself off.
    pub(crate) fn tick_callers(&mut self) {
        if let Some(search) = &mut self.watches.awaited {
            search.poll();
        }
        if let Some(search) = self.watches.awaited.take_if(|search| !search.is_running())
            && let Err(e) = self.watch_found(&search)
        {
            self.say(e, true);
        }
        let ended = self.watches.all.iter_mut().find(|w| !w.told && w.watch.was_too_much());
        if let Some(watching) = ended {
            watching.told = true;
            let name = watching.name.clone();
            self.warn(format!("Stopped watching what calls {name}: it runs so often that the game got too slow"));
        }
    }

    fn watch_found(&mut self, search: &StartSearch) -> Result<(), String> {
        let line = search.line;
        // The user may have said before where it starts, also when nothing else tells.
        let from = search.found.map(|f| f.start);
        let comments = self.comments();
        let headers = comments.iter().filter(|(_, c)| !c.header.is_empty()).map(|(at, _)| *at);
        let known = headers.filter(|at| from.map_or(*at == line, |from| (from..=line).contains(at))).max();
        match (search.found, known) {
            (Some(found), _) if found.why == Why::Tables => self.watch_start(found.start, None),
            (_, Some(known)) => self.watch_start(known, None),
            (Some(found), None) => self.watch_start(found.start, Some(found.why)),
            (None, None) => {
                Err("where this function starts was not found: add it to Functions, and watch it from there".into())
            }
        }
    }
}
