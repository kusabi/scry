//! Code that is not as its file has it, found for one module at a time.

use crate::{Progress, Running, Session};
use scry_core::patches::{Patch, changed_code};
use scry_core::process::Module;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{TryRecvError, channel};

/// One change, and what is known of who made it.
pub struct Change {
    pub patch: Patch,
    /// A script of the table that is on and names the place, or our own writes in Memory.
    pub by: Option<String>,
}

#[derive(Default)]
pub struct ChangedCode {
    pub module: Option<Module>,
    pub found: Vec<Change>,
    pub error: Option<String>,
    running: Option<Running<Result<Vec<Patch>, String>>>,
}

impl ChangedCode {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn cancel(&self) {
        if let Some(running) = &self.running {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

impl Session {
    pub(crate) fn find_changed_code(&mut self, base: u64) -> Result<(), String> {
        let process = self.process()?;
        let module = self.modules.iter().find(|m| m.base == base).cloned().ok_or("that is not a module")?;
        self.changed_code.cancel();
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (send, result) = channel();
        let running = Some(Running { result, progress });
        self.changed_code = ChangedCode { module: Some(module.clone()), running, ..Default::default() };
        std::thread::spawn(move || {
            let _ = send.send(changed_code(&*process, &module, &|| shared.cancel.load(Relaxed)));
        });
        Ok(())
    }

    pub(crate) fn poll_changed_code(&mut self) {
        let Some(running) = &self.changed_code.running else { return };
        let patches = match running.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the search stopped unexpectedly".into()),
        };
        self.changed_code.running = None;
        match patches {
            Ok(patches) => {
                self.changed_code.found =
                    patches.into_iter().map(|patch| Change { by: self.made_by(&patch), patch }).collect();
            }
            Err(e) => self.changed_code.error = Some(e),
        }
    }

    fn made_by(&self, patch: &Patch) -> Option<String> {
        let end = patch.address + patch.now.len() as u64;
        if self.writes.iter().any(|w| w.address < end && patch.address < w.address + w.after.len() as u64) {
            return Some("Change bytes in Memory".into());
        }
        let module = self.changed_code.module.as_ref()?;
        let offset = format!("{:x}", patch.address - module.base);
        let lower = module.name.to_lowercase();
        let names_it = |text: &str| {
            let text = text.to_lowercase();
            text.lines().any(|line| {
                line.contains(&lower)
                    && line.match_indices(&offset).any(|(i, _)| {
                        let after = line[i + offset.len()..].chars().next();
                        !after.is_some_and(|c| c.is_ascii_hexdigit())
                            && !line[..i].ends_with(|c: char| c.is_ascii_hexdigit())
                    })
            })
        };
        self.scripts.iter().find(|s| names_it(s.text())).map(|s| s.name().to_string())
    }
}
