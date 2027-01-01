//! What a thread of the program did, line by line.

use crate::{Address, CodeToken};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum TraceDo {
    /// Records the next thread that gets to the address. An earlier trace is gone.
    Start { wish: TraceWish },
    /// What was recorded stays.
    Stop,
}

/// As the user typed it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TraceWish {
    pub from: Address,
    /// Instructions, and seconds, at most.
    pub most: String,
    pub seconds: String,
    /// Also what is called.
    pub into_calls: bool,
    /// Also code of Windows.
    pub into_windows: bool,
    /// Only code of the module that it starts in.
    pub stays: bool,
    /// Conditions as for a breakpoint, or empty.
    pub start_if: String,
    pub until_if: String,
    /// An address to end at, or empty.
    pub until: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct TraceView {
    /// Another number for each trace. None before the first.
    pub id: Option<u64>,
    /// Nothing got to the address yet.
    pub waiting: bool,
    pub running: bool,
    /// How it stands, in words.
    pub state: String,
    /// Lines that were recorded, and how many of them show.
    pub total: usize,
    pub count: usize,
    pub rows: Vec<TraceRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TraceRow {
    pub line: u32,
    /// Calls that it is inside of.
    pub depth: u32,
    /// It calls something that was recorded, and whether that shows.
    pub call: bool,
    pub open: bool,
    pub address: Address,
    pub place: String,
    pub text: String,
    pub tokens: Vec<CodeToken>,
    /// What it did with memory, in words.
    pub used: Option<String>,
    pub used_at: Option<Address>,
}
