//! Scripts of the table, its Lua, and what they ask the user.

use crate::Address;
use serde::{Deserialize, Serialize};

/// A text that the table keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "text", rename_all = "camelCase")]
pub enum TextOf {
    Script {
        id: u64,
    },
    /// The table's own Lua: it names places and types, and runs by itself.
    TableLua,
    Comments,
}

/// What to do about scripts. Each answers `Reply::Done`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ScriptDo {
    SetText {
        of: TextOf,
        to: String,
    },
    /// Looks for mistakes without changing the program, see `Request::ScriptCheck`. `of` is what the text is
    /// for: Lua of the table is only read, and a script also tried. None: a script that is not in the table.
    Check {
        text: String,
        of: Option<TextOf>,
    },
    CancelCheck,
    /// Gives up turning a script on or off, while it searches or waits.
    CancelTurning {
        id: u64,
    },
    /// Ends the timers of a script's Lua. It stays on.
    StopTimers {
        id: u64,
    },
    /// To `Status::question`.
    AnswerQuestion {
        question: u64,
        yes: bool,
    },
    /// To `Status::lua_box`: the result of the button, none when it was closed, and what was typed.
    AnswerBox {
        question: u64,
        button: Option<i64>,
        text: String,
    },
    /// Runs Lua at once, see `Request::Console`. What the user types needs no other permission.
    RunLua {
        code: String,
    },
    StopLua,
    ClearConsole,
    /// Reads the code at an address, to write a script that changes it: see `Request::Study`.
    Study {
        address: Address,
        /// The script finds its place by the bytes there, which may survive an update of the
        /// program, and not by the address.
        by_bytes: bool,
    },
    CancelStudy,
}

/// How the look for mistakes in a script goes.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct CheckView {
    /// The text that was checked.
    pub text: String,
    /// From 0 to 1 while it runs.
    pub progress: Option<f32>,
    /// What it found to be right.
    pub good: Option<String>,
    pub problem: Option<String>,
    /// The line of the problem, from 1.
    pub line: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ConsoleView {
    pub lines: Vec<ConsoleLine>,
    pub running: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ConsoleLine {
    pub kind: ConsoleKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConsoleKind {
    Typed,
    Printed,
    Returned,
    Error,
}

/// A script that changes code, written by Scry.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct StudyView {
    pub address: Address,
    /// None while it searches.
    pub script: Option<WrittenScript>,
    /// Why no safe script can be written.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct WrittenScript {
    pub place: String,
    /// The symbol that the script gives to the place.
    pub name: String,
    pub text: String,
    /// What the user should know before turning it on.
    pub warnings: Vec<String>,
}

/// Lua that wants to change the program: all the code that will run.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct QuestionView {
    pub id: u64,
    /// The script, by its description.
    pub name: String,
    /// It is on already, and one of its timers got to code that was not shown before.
    pub timer: bool,
    /// What in it changes the program or the table.
    pub writes: Vec<String>,
    pub parts: Vec<CodePart>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct CodePart {
    /// What it is for, in words.
    pub title: String,
    pub code: String,
}

/// A message or question that a script shows.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct BoxView {
    pub id: u64,
    /// The script, or the console.
    pub from: String,
    pub caption: String,
    pub text: String,
    pub warning: bool,
    /// What the box to type in starts with. None: only buttons.
    pub input: Option<String>,
    /// The main one first.
    pub buttons: Vec<BoxButton>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct BoxButton {
    pub label: String,
    pub result: i64,
}
