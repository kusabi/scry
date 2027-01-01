//! Places where the game stops, and going on from there step by step.

use crate::Session;
use scry_core::code::Disassembler;
use scry_core::condition::Condition;
use scry_core::moment::FloatRegister;
use scry_core::watch::{Access, Flow, Kind, Step, Watch};
use std::sync::Arc;

/// Off, it takes none of the processor's places.
pub struct Breakpoint {
    pub id: u64,
    pub watch: Arc<Watch>,
}

/// All since the game was attached to, in the order of their making.
#[derive(Default)]
pub struct Breakpoints {
    pub all: Vec<Breakpoint>,
}

impl Breakpoints {
    pub fn find(&self, id: u64) -> Option<&Breakpoint> {
        self.all.iter().find(|b| b.id == id)
    }

    /// The one that stops before the instruction at an address.
    pub fn at_code(&self, address: u64) -> Option<&Breakpoint> {
        self.all.iter().find(|b| b.watch.access == Access::Code && b.watch.address == address)
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|b| b.watch.is_running()).count()
    }
}

impl Session {
    /// A breakpoint or a watch: no two of them have the same id.
    pub fn watch_of(&self, id: u64) -> Option<&Arc<Watch>> {
        let breakpoint = self.breakpoints.find(id).map(|b| &b.watch);
        breakpoint.or_else(|| self.watches.find(id).map(|w| &w.watch))
    }

    pub(crate) fn set_kind(&mut self, id: u64, kind: Kind) -> Result<(), String> {
        let watch = self.watch_of(id).ok_or("this breakpoint is gone")?.clone();
        if kind == Kind::Software && !watch.access.is_code() {
            return Err("only code can have a software breakpoint".into());
        }
        match &self.watches.watcher {
            Some(watcher) => watcher.set_kind(&watch, kind),
            None => {
                watch.set_wish(kind);
                Ok(())
            }
        }
    }

    /// Whether the game runs, or where it stands still.
    pub fn flow(&self) -> Flow {
        self.watches.watcher.as_ref().map(|w| w.flow()).unwrap_or_default()
    }

    pub(crate) fn add_breakpoint(
        &mut self,
        address: u64,
        size: usize,
        access: Access,
        condition: &str,
    ) -> Result<(), String> {
        let process = self.process()?;
        let same = |b: &&Breakpoint| b.watch.address == address && b.watch.access == access;
        if let Some(id) = self.breakpoints.all.iter().find(same).map(|b| b.id) {
            self.set_condition(id, condition)?;
            return self.turn_breakpoint(id, true);
        }
        if access == Access::Code
            && Disassembler::new(process.is_64, self.modules.clone()).lines(&*process, address, 1).is_empty()
        {
            return Err(format!("there is nothing at {address:X}"));
        }
        let watch = Watch::stop_at(address, size, access, process.pointer_size());
        watch.set_condition(self.condition(condition)?);
        self.run_watch(&watch)?;
        let id = self.watches.new_id();
        self.breakpoints.all.push(Breakpoint { id, watch });
        Ok(())
    }

    pub(crate) fn turn_breakpoint(&mut self, id: u64, on: bool) -> Result<(), String> {
        let watch = self.breakpoints.find(id).ok_or("this breakpoint is gone")?.watch.clone();
        if on {
            return self.run_watch(&watch);
        }
        if let Some(watcher) = &self.watches.watcher {
            watcher.remove(&watch);
        }
        self.watches.settle();
        Ok(())
    }

    pub(crate) fn remove_breakpoint(&mut self, id: u64) -> Result<(), String> {
        self.turn_breakpoint(id, false)?;
        self.breakpoints.all.retain(|b| b.id != id);
        Ok(())
    }

    /// None for an empty text.
    pub fn condition(&self, text: &str) -> Result<Option<Condition>, String> {
        let pointer_size = self.process()?.pointer_size();
        let parse = || Condition::parse(text, self.modules.clone(), pointer_size);
        if text.trim().is_empty() { Ok(None) } else { parse().map(Some) }
    }

    pub(crate) fn set_condition(&mut self, id: u64, text: &str) -> Result<(), String> {
        let condition = self.condition(text)?;
        self.breakpoints.find(id).ok_or("this breakpoint is gone")?.watch.set_condition(condition);
        Ok(())
    }

    pub(crate) fn set_register(&mut self, register: usize, value: u64) -> Result<(), String> {
        match (&self.watches.watcher, self.flow()) {
            (Some(watcher), Flow::Stopped(_)) => watcher.set_register(register, value),
            _ => return Err("registers can only be changed while the game is stopped".into()),
        }
        Ok(())
    }

    pub(crate) fn set_float(&mut self, register: FloatRegister, value: [u8; 16]) -> Result<(), String> {
        match (&self.watches.watcher, self.flow()) {
            (Some(watcher), Flow::Stopped(_)) => watcher.set_float(register, value),
            _ => return Err("registers can only be changed while the game is stopped".into()),
        }
        Ok(())
    }

    pub(crate) fn set_flag(&mut self, bit: u32, on: bool) -> Result<(), String> {
        let (set, clear) = if on { (1 << bit, 0) } else { (0, 1 << bit) };
        match (&self.watches.watcher, self.flow()) {
            (Some(watcher), Flow::Stopped(_)) => watcher.set_flags(set, clear),
            _ => return Err("flags can only be changed while the game is stopped".into()),
        }
        Ok(())
    }

    pub(crate) fn go_on(&mut self) {
        if let Some(watcher) = &self.watches.watcher {
            watcher.go();
        }
    }

    pub(crate) fn step(&mut self, step: Step) -> Result<(), String> {
        match (&self.watches.watcher, self.flow()) {
            (Some(watcher), Flow::Stopped(_)) => watcher.step(step),
            _ => return Err("the game is not stopped: set a breakpoint first".into()),
        }
        Ok(())
    }

    pub(crate) fn run_to(&mut self, address: u64) -> Result<(), String> {
        self.start_watcher()?.run_to(address);
        Ok(())
    }

    /// Tells what went wrong, and lets go of the game once nothing needs the debugger any more.
    pub(crate) fn tick_debugger(&mut self) {
        if let Some(problem) = self.watches.watcher.as_ref().and_then(|w| w.take_problem()) {
            self.warn(problem);
        }
        if let Some(refusal) = self.watches.watcher.as_ref().and_then(|w| w.take_refusal()) {
            self.say(refusal, true);
        }
        self.tick_callers();
        self.watches.settle();
    }

    /// Ends all watches and breakpoints. A stopped game goes on.
    pub(crate) fn let_go(&mut self) {
        self.watches.watcher = None;
    }
}
