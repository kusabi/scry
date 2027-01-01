//! The Intrusive Collector: Scry's code in the game, for what cannot be read from outside. Only ever on the user's say.
//! The questions themselves are in `scry_core::metadata::collector`.

use crate::lua::mono::Mono;
use crate::{ClassKey, Session};
use scry_core::metadata::Compiled;
use scry_core::metadata::collector::Collector;
use scry_core::watch::Flow;
use std::sync::Arc;

impl Session {
    pub(crate) fn attach_collector(&mut self) -> Result<(), String> {
        let process = self.process()?;
        if self.metadata.has_collector() {
            return Ok(());
        }
        if self.metadata.framework.is_some_and(|framework| !framework.compiles()) {
            return Err("the collector is only for Mono games".into());
        }
        self.can_ask_the_game()?;
        let collector = Collector::attach(process, &self.modules)?;
        *self.metadata.collector() = Some(collector);
        self.say("Intrusive Collector attached", false);
        Ok(())
    }

    /// Whether the user has said yes to the risks for the game as it runs now, or it has the collector's page already.
    pub fn knows_collector_risks(&self) -> bool {
        let Some(process) = &self.process else { return false };
        self.has_said_yes_to_collector() || Collector::is_in(process)
    }

    fn has_said_yes_to_collector(&self) -> bool {
        let Some(process) = &self.process else { return false };
        self.metadata.has_collector()
            || self.collector_games.iter().any(|game| game.pid == process.pid && game.is_alive())
    }

    /// What Lua needs for the original's Mono functions.
    pub(crate) fn show_mono(&self, mono: &mut Mono) {
        mono.collector = Arc::downgrade(&self.metadata.collector);
        mono.may_collect = self.has_said_yes_to_collector();
        mono.is_stopped = self.can_ask_the_game().is_err();
    }

    pub(crate) fn accept_collector(&mut self) -> Result<(), String> {
        let process = self.process()?;
        // Holding on to it keeps Windows from giving its number to another program.
        self.collector_games.retain(|game| game.is_alive() && game.pid != process.pid);
        self.collector_games.push(process);
        Ok(())
    }

    pub(crate) fn detach_collector(&mut self) {
        if self.metadata.drop_collector() {
            self.say("Intrusive Collector detached", false);
        }
    }

    /// Attaches the collector first if need be.
    pub(crate) fn compile_method(&mut self, key: &ClassKey, token: u32) -> Result<(), String> {
        let process = self.process()?;
        let found = self.metadata.found.clone().ok_or("the names of this game are not read yet")?;
        let class = found.class(&key.assembly, &key.name, key.generics).ok_or("the game has no such class any more")?;
        let methods = &found.classes[class].methods;
        let index = methods.iter().position(|m| m.token == token).ok_or("the class has no such method any more")?;
        if let Some(why) = found.why_no_code(class, index) {
            return Err(why.into());
        }
        self.attach_collector()?;
        self.can_ask_the_game()?;
        let changed = "the game has loaded more code meanwhile: try again in a moment";
        let home = found.home(&*process, class).ok_or(changed)?;
        let name = &methods[index].name;
        let code = {
            let mut slot = self.metadata.collector();
            slot.as_mut().ok_or("the Intrusive Collector is not attached")?.compile(home, token, name)?
        };
        // The game has it in its own table by now, unless that is one we do not know.
        let mut compiled = found.compiled(&*process);
        if compiled.start(class, token).is_none() {
            compiled = compiled.with(Compiled { class, token, start: code, size: 1 });
        }
        self.metadata.compiled = Arc::new(compiled);
        self.say(format!("Compiled {}.{name}: its code is at {code:X}", found.classes[class].name), false);
        Ok(())
    }

    /// A stopped game would not answer, and the question would stay in there.
    fn can_ask_the_game(&self) -> Result<(), String> {
        match self.flow() {
            Flow::Runs => Ok(()),
            _ => Err("the game is stopped: let it go on first".into()),
        }
    }
}
