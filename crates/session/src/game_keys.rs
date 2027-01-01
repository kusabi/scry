//! Keys of the user's own that work while the game is in front, as those of cheats do (`hotkeys.rs`): for scans,
//! pausing and the game's speed. They are a setting of Scry, not part of a table.

use crate::{Action, Session};
use scry_core::scan::Test;
use scry_core::watch::Flow;

/// The speeds that faster and slower go through.
const SPEEDS: [f64; 4] = [0.5, 1.0, 2.0, 5.0];

macro_rules! game_keys {
    ($($name:ident $id:literal $title:literal,)*) => {
        /// What one of these keys can do.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum GameKey { $($name,)* }

        impl GameKey {
            pub const ALL: &[GameKey] = &[$(GameKey::$name,)*];

            /// Used in the settings file: do not change.
            pub fn id(self) -> &'static str {
                match self { $(GameKey::$name => $id,)* }
            }

            pub fn title(self) -> &'static str {
                match self { $(GameKey::$name => $title,)* }
            }
        }
    };
}

game_keys! {
    Changed "scan.changed" "Next scan: changed",
    Unchanged "scan.unchanged" "Next scan: unchanged",
    Increased "scan.increased" "Next scan: increased",
    Decreased "scan.decreased" "Next scan: decreased",
    UndoScan "scan.undo" "Undo last scan",
    Pause "pause" "Pause the game, or let it go on",
    Faster "speed.faster" "Game faster",
    Slower "speed.slower" "Game slower",
    Normal "speed.normal" "Game at normal speed",
}

impl Session {
    /// Those without keys are left out.
    pub fn set_game_keys(&mut self, mut keys: Vec<(GameKey, Vec<u16>)>) {
        keys.retain(|(_, k)| !k.is_empty());
        self.hotkeys.own = keys;
        self.hotkeys.known_for = None;
    }

    /// False when it could not be done. A failure that has something to say has said it.
    pub(crate) fn do_game_key(&mut self, key: GameKey) -> bool {
        let scan = |s: &mut Session, test| {
            let before = s.scan.results.clone();
            let started = s.run(Action::NextScan(test));
            if started {
                s.hotkeys.scanning = Some(before);
            }
            started
        };
        let speed = self.speed();
        match key {
            GameKey::Changed => scan(self, Test::Changed),
            GameKey::Unchanged => scan(self, Test::Unchanged),
            GameKey::Increased => scan(self, Test::Increased),
            GameKey::Decreased => scan(self, Test::Decreased),
            GameKey::UndoScan => self.scan.can_undo() && self.run(Action::UndoScan),
            GameKey::Pause => match self.flow() {
                Flow::Stopped(_) => self.run(Action::Continue),
                _ => self.run(Action::Pause),
            },
            GameKey::Faster => SPEEDS.into_iter().find(|s| *s > speed).is_some_and(|s| self.run(Action::SetSpeed(s))),
            GameKey::Slower => {
                SPEEDS.into_iter().rev().find(|s| *s < speed).is_some_and(|s| self.run(Action::SetSpeed(s)))
            }
            GameKey::Normal => self.run(Action::SetSpeed(1.0)),
        }
    }
}
