//! What the user can set about the engine. It is kept in a file, and does not belong to a table.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "set", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OptionDo {
    /// When the Lua of a script may change the program.
    Lua {
        rule: LuaRule,
    },
    /// The debugger that puts code into the program, which also sees threads that hide from
    /// Windows' own.
    Debugger {
        inside: bool,
    },
    /// Whether the keys of the table's entries work.
    Hotkeys {
        on: bool,
    },
    Sounds {
        on: bool,
    },
    /// Keys as Windows numbers them, empty for none.
    GameKey {
        id: String,
        keys: Vec<u16>,
    },
    /// Whether an AI on this computer may use Scry, and how far.
    Ai {
        on: bool,
        level: AiLevel,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LuaRule {
    Always,
    /// Asks for code that was not allowed before.
    New,
    #[default]
    Ask,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AiLevel {
    /// Read, scan, and find what uses a value.
    #[default]
    Look,
    /// Also change the table.
    Table,
    /// Also write to the program, pause it, and turn scripts on.
    Game,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OptionsView {
    pub lua: LuaRule,
    pub inside: bool,
    /// The program hides threads from Windows' debugger.
    pub hides: bool,
    pub hotkeys: bool,
    pub sounds: bool,
    pub game_keys: Vec<GameKeyRow>,
    /// Every key that can be used.
    pub keys: Vec<KeyName>,
    pub ai: AiView,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct GameKeyRow {
    pub id: String,
    pub title: String,
    pub keys: Vec<u16>,
    /// Such as `Ctrl+F1`. Empty for none.
    pub names: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct KeyName {
    pub key: u16,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct AiView {
    pub on: bool,
    /// It is ready. Else it could not start.
    pub open: bool,
    pub level: AiLevel,
    /// Adds Scry to Claude Code. It has a key in it that must not be shared.
    pub command: Option<String>,
    /// Seconds since it last asked for something. None when it did not lately.
    pub seen: Option<u64>,
    /// What it did, the latest first.
    pub deeds: Vec<DeedRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct DeedRow {
    pub text: String,
    /// Why it was not done.
    pub problem: Option<String>,
    pub count: u32,
    /// Seconds since.
    pub age: u64,
}

/// A key of an entry of the table.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HotkeyRow {
    /// Which of the entry's keys it was, from 0. None for a new one.
    pub from: Option<usize>,
    /// One of `EntryKeys::actions`, or another that the file has.
    pub action: String,
    pub keys: Vec<u16>,
    /// The same as text. Not read when it is sent.
    #[serde(default)]
    pub names: String,
    /// What to set, add or subtract.
    pub value: String,
}

/// The keys of an entry, and what one can choose from.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct EntryKeys {
    pub hotkeys: Vec<HotkeyRow>,
    pub actions: Vec<HotkeyAction>,
    pub keys: Vec<KeyName>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct HotkeyAction {
    pub id: String,
    pub title: String,
    /// It needs a value.
    pub value: bool,
}

/// A value that an entry can be set to by name.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct NamedValue {
    pub value: String,
    pub label: String,
}

/// Unsaved changes of a Scry that ended without warning.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct RecoveryRow {
    /// For `Request::Recover`.
    pub name: String,
    /// The table's file. None for a new table.
    pub path: Option<String>,
    /// Seconds since they were written, in minutes.
    pub age: u64,
    /// How many more there are.
    pub more: usize,
}

/// How fast the program's clock goes.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct SpeedView {
    /// 1 is normal.
    pub speed: f64,
    /// It has asked for the time since, so it can have had an effect.
    pub noticed: bool,
}

/// Code that is not as its file has it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ChangedView {
    pub module: Option<String>,
    pub running: bool,
    pub problem: Option<String>,
    pub rows: Vec<ChangedRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ChangedRow {
    pub address: crate::Address,
    pub place: String,
    /// In hexadecimal.
    pub original: String,
    pub now: String,
    /// Who changed it, if that is known.
    pub by: Option<String>,
}
