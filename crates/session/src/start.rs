//! Where a function starts, looked for in the background: `scry_core::origin`.

use crate::{Running, Session};
use scry_core::metadata::CompiledCode;
use scry_core::origin::{Code, Origin};
use scry_core::process::{Module, Process};
use scry_core::scan::Progress;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{TryRecvError, channel};

pub struct StartSearch {
    /// The line whose function it is.
    pub line: u64,
    /// The best so far: at first only from the code close by.
    pub found: Option<Origin>,
    /// Whether anything was found out yet, if only that it is not known.
    pub has_answer: bool,
    running: Option<Running<Option<Origin>>>,
}

impl StartSearch {
    /// Whether it still goes through the game's code for calls.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

impl Drop for StartSearch {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

impl StartSearch {
    pub(crate) fn begin(
        process: Arc<Process>,
        modules: Arc<Vec<Module>>,
        compiled: Arc<CompiledCode>,
        line: u64,
    ) -> StartSearch {
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (send, result) = channel();
        let running = Some(Running { result, progress });
        std::thread::spawn(move || {
            let regions = process.regions();
            let code = Code {
                memory: &*process,
                modules: &modules,
                regions: &regions,
                compiled: Some(&compiled),
                is_64: process.is_64,
            };
            let stop = || shared.cancel.load(Relaxed);
            if send.send(code.near(line, &stop)).is_ok() {
                _ = send.send(code.origin(line, &stop));
            }
        });
        StartSearch { line, found: None, has_answer: false, running }
    }

    pub(crate) fn poll(&mut self) {
        while let Some(running) = &self.running {
            match running.result.try_recv() {
                Ok(found) => (self.found, self.has_answer) = (found, true),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => (self.running, self.has_answer) = (None, true),
            }
        }
    }
}

impl Session {
    pub(crate) fn find_start(&mut self, line: u64) -> Result<(), String> {
        self.start_search =
            Some(StartSearch::begin(self.process()?, self.modules.clone(), self.metadata.compiled.clone(), line));
        Ok(())
    }

    pub(crate) fn poll_start(&mut self) {
        if let Some(search) = &mut self.start_search {
            search.poll();
        }
    }
}
