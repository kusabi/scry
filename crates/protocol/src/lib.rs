//! What clients and the engine say to each other, and nothing else.
//!
//! The types for TypeScript are made from these: run `just types` after a change.
//! They talk over a named pipe, one line of JSON each way: a `Message`, then
//! `{"Ok": …}` or `{"Err": "what went wrong"}`.

mod address;
mod classes;
#[cfg(feature = "client")]
mod client;
mod format;
mod functions;
mod memory;
mod objects;
mod options;
mod path;
mod place;
mod pointers;
mod registers;
mod request;
mod scan;
mod scripts;
mod status;
mod touch;
mod trace;
mod value;
mod watch;

pub use address::{Address, NotAnAddress};
pub use classes::{
    ClassDo, ClassField, ClassHit, ClassMethod, ClassName, ClassProperty, ClassRef, ClassUse, ClassView, ClassesView,
};
#[cfg(feature = "client")]
pub use client::{Build, Client, Events, Pushed};
pub use format::{Format, Style};
pub use functions::{ConnectionRow, ConnectionsView, FunctionRow};
pub use memory::{ModuleRow, RegionRow};
pub use objects::{
    FIELD_TYPES, FieldEdit, FieldKind, FindValue, Follow, GlobalEdit, GlobalRow, KnownView, ObjectColumn, ObjectDo,
    ObjectLine, ObjectNode, ObjectView, SuggestedRow, SuggestedView, TypeRow, ValuePath, WayLine,
};
pub use options::{
    AiLevel, AiView, ChangedRow, ChangedView, DeedRow, EntryKeys, GameKeyRow, HotkeyAction, HotkeyRow, KeyName,
    LuaRule, NamedValue, OptionDo, OptionsView, RecoveryRow, SpeedView,
};
pub use path::{BadPath, MOST_OFFSETS, offset_text, parse_offset, path_text, split_path};
pub use place::Place;
pub use pointers::{
    PointerAim, PointerDo, PointerRow, PointerSettings, PointerSort, PointerStarts, PointerWish, PointersView,
};
pub use registers::{FlagRow, FrameRow, HintKind, RegisterRow, RegistersView, StackWord, ValueHint};
pub use request::{Access, BreakKind, CodeFind, Edit, GroupEdit, PathView, Reply, Request, Rows, StepKind};
pub use scan::{Choice, Compare, Scope, Test};
pub use scripts::{
    BoxButton, BoxView, CheckView, CodePart, ConsoleKind, ConsoleLine, ConsoleView, QuestionView, ScriptDo, StudyView,
    TextOf, WrittenScript,
};
use serde::{Deserialize, Serialize};
pub use status::{
    BreakpointRow, CodeHit, CodeLine, CodeSearchState, CodeToken, DebuggerState, EntryRow, Failure, FoundText,
    FunctionRef, GroupRow, GroupState, HitRow, MessageRow, PatchRow, PausedRow, ProcessInfo, ProcessState, Replacement,
    ScanState, Status, TableState, TargetRef, TokenKind, TouchRow, WatchRow,
};
use std::path::Path;
use std::time::UNIX_EPOCH;
pub use touch::{Collected, OperandRow, ReachedRow, TouchView};
pub use trace::{TraceDo, TraceRow, TraceView, TraceWish};
pub use value::{Notation, Number, ValueError, ValueType, pattern, real};
pub use watch::{Bytes, Event, Look, Want};

/// Goes up when a message, request or reply changes shape.
pub const PROTOCOL: u32 = 6;

/// Most bytes that one look at memory gives, and that one write takes.
pub const MOST_BYTES: usize = 4096;

/// How many different places `Request::Collect` keeps.
pub const MOST_REACHED: usize = 4096;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Message {
    /// Answered with a `Hello`. Never changes shape, so that versions can tell each other apart.
    Hello,
    Do(Request),
    /// Memory as it is. Not a `Request`: bytes do not travel as JSON. Answered with a line,
    /// `{"Ok": n}` or `{"Err": …}`, and after an `Ok` with `n` bytes: the memory, then as many
    /// bytes that are 1 where it could be read and 0 where not.
    Read {
        address: Address,
        length: usize,
    },
    /// Turns the connection into a stream, see `watch.rs`. Answered with `{"Ok": n}`,
    /// the number of the stream, and then the engine only writes `Event` lines to it, as what is
    /// wanted changes. The client only reads: one end of a pipe cannot read and write at once.
    Watch,
    /// Replaces what a stream watches, from another connection. Nothing is sent until it is told.
    Want {
        stream: u64,
        want: Want,
    },
    /// The client is done for good: the engine ends, unless another client is connected.
    Leave,
    /// The engine ends, whoever is connected.
    Stop,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Hello {
    pub protocol: u32,
    pub pid: u32,
    /// Tells builds apart, see `build_of`.
    pub build: u64,
}

/// When a program was built. Copies of it say the same.
pub fn build_of(program: &Path) -> u64 {
    let modified = std::fs::metadata(program).and_then(|m| m.modified());
    let since = modified.ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_millis() as u64)
}

/// Every user has an engine, and development one beside the installed one.
/// `SCRY_PIPE` names another, for tests.
pub fn pipe_name() -> String {
    let name = std::env::var("SCRY_PIPE").unwrap_or_else(|_| {
        let user = std::env::var("USERNAME").unwrap_or_default();
        let kind = if cfg!(debug_assertions) { "-dev" } else { "" };
        format!("scry-engine{kind}-{user}")
    });
    format!(r"\\.\pipe\{name}")
}
