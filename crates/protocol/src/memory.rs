//! What the memory of the target is made of.

use crate::Address;
use serde::{Deserialize, Serialize};

/// A program or library loaded into the process.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ModuleRow {
    /// File name, like `game.exe`.
    pub name: String,
    pub base: Address,
    pub size: u64,
    /// Where its code starts, or the module itself if it has none.
    pub code: Address,
}

/// The memory around an address: the pages from its own on that are alike.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RegionRow {
    /// Like `Execute/Read`, `Read/Write` or `Free`.
    pub protection: String,
    /// Where what was allocated as one starts.
    pub allocation_base: Address,
    pub base: Address,
    pub size: u64,
    /// File name of the module it is in.
    pub module: Option<String>,
}
