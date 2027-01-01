//! Functions that the table knows, and how they are connected.

use crate::Address;
use serde::{Deserialize, Serialize};

/// A function with a name: a line of code with a text above it, see `Request::SetComment`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FunctionRow {
    pub id: u64,
    /// Without what it returns and takes.
    pub name: String,
    /// The first line of the text above it.
    pub signature: String,
    /// The lines after that.
    pub note: String,
    /// As the table keeps it.
    pub place: String,
    /// Where it is now.
    pub address: Option<Address>,
    /// The types of the table that the signature names.
    pub types: Vec<String>,
}

/// What a function calls, and what calls it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ConnectionsView {
    /// No function starts at the address: this is probably the one that is meant.
    pub start: Option<Address>,
    /// From 0 to 1 while the callers are searched for.
    pub progress: Option<f32>,
    pub callers: Vec<ConnectionRow>,
    pub calls: Vec<ConnectionRow>,
    /// Code that takes the address, maybe to call it later.
    pub takers: Vec<ConnectionRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ConnectionRow {
    /// Of the function, or of the line when that is all that is known.
    pub address: Address,
    pub place: String,
    /// Of the table, or of the module.
    pub name: Option<String>,
    /// The function of the table, if it is one.
    pub function: Option<u64>,
    /// The lines that call.
    pub lines: Vec<Address>,
}
