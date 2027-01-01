//! How fast the game runs. The engine puts code in the game for it, only once the user asks for another speed.

use crate::Session;
use scry_core::speed::{Speed, check};

impl Session {
    /// 1 is normal.
    pub fn speed(&self) -> f64 {
        self.speed.as_ref().map_or(1.0, Speed::speed)
    }

    /// How many seconds the game's clock is ahead of the real one. None when it is the real one.
    pub fn speed_ahead(&self) -> Option<f64> {
        self.speed.as_ref().map(Speed::ahead)
    }

    /// False while the game has not asked for the time since the speed changed, so that it cannot have had any effect.
    pub fn speed_is_noticed(&self) -> bool {
        self.speed.as_ref().is_none_or(Speed::was_asked)
    }

    pub(crate) fn set_speed(&mut self, speed: f64) -> Result<(), String> {
        check(speed)?;
        let process = self.process()?;
        if speed == 1.0 {
            return self.back_to_normal().map(|()| self.say("The game runs at normal speed", false));
        }
        let mut new = match self.speed.take() {
            Some(new) => new,
            None => {
                let modules = process.modules().map_err(|e| format!("cannot read the game's modules: {e}"))?;
                Speed::install(&process, &modules)?
            }
        };
        let done = new.set(speed);
        // Also when it could not be changed: then it is as fast as before.
        self.speed = Some(new);
        if done.is_err() && self.speed() == 1.0 {
            let _ = self.back_to_normal();
        }
        done.map(|()| self.say(format!("The game runs at {speed}x"), false))
    }

    /// Puts Windows' functions back when that makes no jump in the game's clock, else they go on at normal speed.
    fn back_to_normal(&mut self) -> Result<(), String> {
        let Some(mut speed) = self.speed.take() else { return Ok(()) };
        let done = speed.set(1.0).and_then(|()| speed.remove());
        if done != Ok(true) {
            self.speed = Some(speed);
        }
        done.map(|_| ())
    }

    /// Before the game is left to itself.
    pub(crate) fn end_speed(&mut self) {
        let is_alive = self.process.as_ref().is_some_and(|p| p.is_alive());
        if is_alive && let Err(e) = self.back_to_normal() {
            self.warn(format!("The game's speed could not be put back to normal: {e}"));
        }
        self.speed = None;
    }

    /// An earlier Scry that ended unexpectedly may have left a game fast. Only looks, and changes nothing.
    pub(crate) fn find_speed(&mut self) {
        let Some(process) = &self.process else { return };
        self.speed = Speed::find(process, &self.modules);
        if self.speed() != 1.0 {
            self.say(format!("This game still runs at {}x from before", self.speed()), false);
        }
    }
}
