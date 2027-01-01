//! Pointer scans: the ways to a value that survive a restart of the program.

use crate::{Address, ValueType};
use serde::{Deserialize, Serialize};

/// What to do with the ways. Each answers `Reply::Done`, and works in the background.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PointerDo {
    Find {
        /// The entry it is for: what is added has its name and type. Else `address` and `kind`.
        entry: Option<u64>,
        address: Option<Address>,
        kind: ValueType,
        settings: PointerSettings,
    },
    Cancel,
    /// Keeps only the ways that lead there now, as after a restart of the program.
    Compare {
        aim: PointerAim,
    },
    /// Back to the ways before the last search, comparison or file.
    Undo,
    Save {
        path: String,
    },
    Open {
        path: String,
    },
    Forget,
    /// Which to list, and in what order.
    List {
        wish: PointerWish,
    },
    /// Puts these rows of the list in the table. At most 200.
    Add {
        rows: Vec<usize>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct PointerSettings {
    /// The most offsets on the way, 1 to 10.
    pub depth: usize,
    /// The largest offset, in hexadecimal, up to FFFFF.
    pub reach: String,
    pub starts: PointerStarts,
    /// What every way has to end with, in hexadecimal, if that is known. The last one is next to
    /// the value.
    pub ends: Vec<String>,
}

/// The modules that a way may start in.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "in", rename_all = "camelCase")]
pub enum PointerStarts {
    Any,
    NotWindows,
    Only { names: Vec<String> },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "to", rename_all = "camelCase")]
pub enum PointerAim {
    /// Hexadecimal or `module+offset`.
    Address { address: String },
    /// Any place that holds this.
    Value { value: String },
    /// To where the way in this row leads now.
    Row { row: usize },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct PointerWish {
    pub module: Option<String>,
    /// How many offsets.
    pub length: Option<usize>,
    /// These follow each other somewhere on the way, in hexadecimal.
    pub offsets: Vec<String>,
    /// What they lead to now.
    pub value: Option<String>,
    pub sort: Option<PointerSort>,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "by", rename_all = "camelCase")]
pub enum PointerSort {
    Base,
    Offset { number: usize },
    Address,
    Value,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PointersView {
    /// What the value is called. Empty before the first search.
    pub name: String,
    /// Ways that there are, and those that the wish lists.
    pub total: usize,
    pub count: usize,
    /// How many there were before the last comparison.
    pub before: Option<usize>,
    /// From 0 to 1 while it searches or compares.
    pub progress: Option<f32>,
    pub comparing: bool,
    pub can_undo: bool,
    /// The list is being sorted or filtered.
    pub arranging: bool,
    /// What the search left out, in words.
    pub cut: Option<String>,
    /// The longest way.
    pub depth: usize,
    /// Those that the ways start in.
    pub modules: Vec<String>,
    pub rows: Vec<PointerRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct PointerRow {
    /// `module+offset`.
    pub base: String,
    /// In hexadecimal, the one that is followed first in front.
    pub offsets: Vec<String>,
    /// Where it leads now.
    pub address: Option<Address>,
    pub value: Option<String>,
}
