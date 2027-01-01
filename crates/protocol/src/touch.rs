//! What an instruction found by a watch worked with.

use crate::{Address, FrameRow, RegistersView, StackWord};
use serde::{Deserialize, Serialize};

/// What an instruction found by a watch worked with, the latest time it ran.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct TouchView {
    /// The general registers as the thread had them right after the instruction. The floating-point
    /// ones are not kept, so those rows are empty.
    pub registers: RegistersView,
    /// The calls that led there, worked out from a copy of the top of the stack. At most 256. It
    /// is empty if the copy could not be taken.
    pub frames: Vec<FrameRow>,
    /// The top of the stack from that copy, as far as it was taken. At most 256.
    pub words: Vec<StackWord>,
    /// What the instruction read or wrote, worked out from the registers.
    pub operands: Vec<OperandRow>,
}

/// What `Request::Collect` has found so far.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Collected {
    /// How many different places were met.
    pub count: usize,
    /// How many it keeps. Beyond that, new places are not kept, see `full`.
    pub most: usize,
    /// Whether a place was met that did not fit: the list is not all of them.
    pub full: bool,
}

/// A place in memory that an instruction met while it was collected, see `Request::Reached`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ReachedRow {
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// In bytes.
    pub size: u64,
    pub read: bool,
    pub written: bool,
    /// Hexadecimal, what is there now. None if it cannot be read, or is more than 8 bytes.
    pub value: Option<String>,
    /// How often it was met. Too low when the watch is `limited`.
    pub count: u64,
}

/// A place in memory that an instruction reads or writes.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct OperandRow {
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// In bytes.
    pub size: u64,
    pub read: bool,
    pub written: bool,
    /// Hexadecimal, what is there now. None if it cannot be read, or is more than 8 bytes.
    pub value: Option<String>,
}
