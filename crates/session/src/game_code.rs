//! The code of the game's own modules, read in the background when a page needs its texts or fixed addresses.

use crate::Session;
use scry_core::dissect::ModuleCode;
use scry_core::process::Module;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

type Answer = (Vec<Arc<ModuleCode>>, Vec<(u64, usize)>);

#[derive(Default)]
pub struct GameCode {
    pub modules: Vec<Arc<ModuleCode>>,
    /// Fixed addresses that hold a pointer, each with how often the code uses it, the most used first.
    pub pointers: Vec<(u64, usize)>,
    /// Goes up with every answer.
    pub revision: u64,
    /// The modules that were asked for.
    wanted: Vec<Module>,
    running: Option<Receiver<Answer>>,
}

impl GameCode {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

/// The program, and what came with it: not Windows' libraries or those of other folders.
fn own(modules: &[Module]) -> Vec<Module> {
    let folder = modules.first().and_then(|m| Path::new(&m.path).parent()).map(|f| f.to_string_lossy().to_lowercase());
    let is_own =
        |m: &&Module| !m.is_system() && folder.as_ref().is_some_and(|f| m.path.to_lowercase().starts_with(f.as_str()));
    modules.iter().enumerate().filter(|(i, m)| *i == 0 || is_own(m)).map(|(_, m)| m.clone()).collect()
}

impl Session {
    pub(crate) fn read_game_code(&mut self) -> Result<(), String> {
        let process = self.process()?;
        let wanted = own(&self.modules);
        if self.game_code.wanted == wanted {
            return Ok(());
        }
        self.game_code.wanted = wanted.clone();
        let code = self.code.clone();
        let (send, result) = channel();
        self.game_code.running = Some(result);
        std::thread::spawn(move || {
            let regions = process.regions();
            let read = wanted.iter().filter_map(|m| code.read(&*process, m, &regions, process.is_64));
            let modules: Vec<_> = read.collect();
            let mut pointers: Vec<_> = modules.iter().flat_map(|m| m.static_pointers(&*process, &regions)).collect();
            pointers.sort_by_key(|p| (std::cmp::Reverse(p.1), p.0));
            let _ = send.send((modules, pointers));
        });
        Ok(())
    }

    pub(crate) fn poll_game_code(&mut self) {
        let Some(running) = &self.game_code.running else { return };
        let answer = running.try_recv();
        if matches!(answer, Err(TryRecvError::Empty)) {
            return;
        }
        (self.game_code.modules, self.game_code.pointers) = answer.unwrap_or_default();
        self.game_code.running = None;
        self.game_code.revision += 1;
    }
}
