//! The smaller choices that requests carry.

use crate::{Address, HotkeyRow, Notation, Style, ValueType};
use serde::{Deserialize, Serialize};

/// What to find in the code.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CodeFind {
    /// Code that names this address, as data or as the place of a jump or call.
    Uses { address: Address },
    /// Code that calls or jumps straight to the function that starts here.
    Callers { address: Address },
    /// The texts, in UTF-8 and UTF-16, that the code refers to, and that hold this one. Case
    /// does not matter.
    Text { text: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Write,
    Read,
    ReadOrWrite,
    /// The address is that of a function: who calls it.
    Callers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    /// One instruction, into the call if it is one.
    Into,
    /// One instruction, but a call runs to its end.
    Over,
    /// Until the function returns to its caller.
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BreakKind {
    /// Before the instruction at the address runs.
    Code,
    Written,
    Accessed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "field", content = "to", rename_all = "camelCase")]
pub enum GroupEdit {
    Description(String),
    /// What is in it shows only while it is on.
    HideWhenOff(bool),
    TogglesEntries(bool),
    PassesValues(bool),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "field", content = "to", rename_all = "camelCase")]
pub enum Edit {
    Description(String),
    /// A place, or a whole pointer path such as `[[game.exe+1A2B]+10]+8`, which sets the offsets.
    Address(String),
    /// The offsets of the path, in hexadecimal, the first one that is followed first.
    Offsets(Vec<String>),
    Kind(ValueType),
    Value(String),
    Notation(Notation),
    /// Byte order of numbers, and encoding of text. Ends a freeze: its bytes were in the old one.
    Style(Style),
    /// What is in the entry shows only while it is frozen.
    HideWhenOff(bool),
    /// `RRGGBB`, or none for the usual one. Groups and scripts can have one too.
    Color(Option<String>),
    /// Bytes of a text or of bytes. From 1 to 4096.
    Length(usize),
    Hotkeys(Vec<HotkeyRow>),
}
