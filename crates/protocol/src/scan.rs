//! What a scan looks for, and where.

use crate::Address;
use serde::{Deserialize, Serialize};

/// What a place must be like to stay in the results, with values as the user typed them.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "values", rename_all = "camelCase")]
pub enum Test {
    Exact(String),
    Bigger(String),
    Smaller(String),
    Between(String, String),
    Unknown,
    Changed,
    Unchanged,
    Increased,
    Decreased,
    IncreasedBy(String),
    DecreasedBy(String),
    /// By a percentage of the old value: one number, which means what rounds to it, or a
    /// range. A value that was 0 has no percentage.
    IncreasedByPercent(String, Option<String>),
    DecreasedByPercent(String, Option<String>),
    /// Turns a test round.
    Not(Box<Test>),
}

/// Which earlier values a next scan compares with, for tests such as changed or increased.
/// A place that scan did not find fails such a test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Compare {
    /// The results as they are.
    #[default]
    Previous,
    /// The first scan.
    First,
    /// Those kept with `SaveScan`.
    Saved,
}

/// Whether memory must have a property, must not, or may.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Yes,
    No,
    #[default]
    Either,
}

impl Choice {
    pub fn allows(self, has: bool) -> bool {
        match self {
            Choice::Yes => has,
            Choice::No => !has,
            Choice::Either => true,
        }
    }
}

/// Which memory a first scan looks at.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct Scope {
    /// Bytes are searched for in code, which is not writable: for them `Yes` counts as `Either`.
    pub writable: Choice,
    pub executable: Choice,
    /// Also memory shared through a file or section. Emulators often keep the game's memory there.
    pub shared: bool,
    /// Only memory from here on, if given.
    pub from: Option<Address>,
    /// Only memory below here, if given.
    pub to: Option<Address>,
    /// Values are looked for at multiples of this: 1, 2, 4 or 8. Without it, the size of the
    /// value, 4 at most.
    pub align: Option<u8>,
}

impl Default for Scope {
    fn default() -> Self {
        Scope { writable: Choice::Yes, executable: Choice::Either, shared: false, from: None, to: None, align: None }
    }
}
