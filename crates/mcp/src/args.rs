//! What each tool is given. The comments are what the AI reads.

use schemars::{JsonSchema, Schema, SchemaGenerator};
use scry_table::NodeId;
use serde::Deserialize;

/// The number of an entry, as `list_entries` gives it.
#[derive(Clone, Copy, Deserialize)]
#[serde(transparent)]
pub struct Id(pub NodeId);

impl JsonSchema for Id {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Id".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "integer", "minimum": 0, "description": "The id of an entry, from `list_entries`" })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Entries {
    /// Only entries whose name, address or script has this text, whatever the case.
    pub search: Option<String>,
    /// Only what is inside this entry.
    pub inside: Option<Id>,
    /// How many to skip.
    #[serde(default)]
    pub from: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: Id,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadMemory {
    pub address: String,
    /// `Byte`, `2 Bytes`, `4 Bytes`, `8 Bytes`, `Float`, `Double`, `Pointer`, `String`, `Unicode String` or
    /// `Array of byte`.
    #[serde(rename = "type")]
    pub kind: String,
    /// How many letters or bytes, for text and `Array of byte`. 64 if left out.
    pub length: Option<usize>,
    /// How many values one after the other, at most 256.
    pub count: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Disassemble {
    pub address: String,
    /// Lines from the address on, at most 200. 30 if left out.
    pub lines: Option<usize>,
    /// Lines before the address too, at most 100.
    #[serde(default)]
    pub before: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    Exact,
    Bigger,
    Smaller,
    /// From `value` to `value2`.
    Between,
    /// Any value, to narrow down later. Takes gigabytes on disk in a large game.
    Unknown,
    Changed,
    Unchanged,
    Increased,
    Decreased,
    IncreasedBy,
    DecreasedBy,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScanFirst {
    /// `Byte`, `2 Bytes`, `4 Bytes`, `8 Bytes`, `Float`, `Double`, `String`, `Unicode String` or `Array of byte`
    /// (with `??` for bytes that may be anything).
    #[serde(rename = "type")]
    pub kind: String,
    /// `exact`, `bigger`, `smaller`, `between` or `unknown`.
    pub compare: Compare,
    /// Decimal for numbers.
    pub value: Option<String>,
    pub value2: Option<String>,
    /// Also search memory that the game cannot write, such as its code.
    #[serde(default)]
    pub read_only_too: bool,
    /// Only in this module, such as `game.exe`.
    pub module: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScanNext {
    pub compare: Compare,
    pub value: Option<String>,
    pub value2: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// How many to skip.
    #[serde(default)]
    pub from: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub address: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    /// Whatever the case. All when left out.
    pub search: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub name: String,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Uses {
    Writes,
    ReadsOrWrites,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchValue {
    pub address: String,
    /// 1, 2, 4 or 8 bytes.
    pub size: usize,
    pub finds: Uses,
    /// What the value is, for the user, such as `Health`.
    pub name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchId {
    pub watch: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewEntry {
    /// What it is, for the user.
    pub name: String,
    /// `[[game.exe+10]+8]+4` for a path through pointers, or `+10` to count from the entry that it is inside of.
    pub address: String,
    /// `Byte`, `2 Bytes`, `4 Bytes`, `8 Bytes`, `Float`, `Double`, `String` or `Array of byte`.
    #[serde(rename = "type")]
    pub kind: String,
    /// How many letters or bytes, for text and `Array of byte`.
    pub length: Option<usize>,
    /// The entry to put it in. Last in the table when left out.
    pub inside: Option<Id>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewGroup {
    pub name: String,
    pub inside: Option<Id>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewScript {
    pub name: String,
    /// Auto Assembler as tables expect, with [ENABLE] and a [DISABLE] that puts everything back.
    pub script: String,
    pub inside: Option<Id>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditEntry {
    pub id: Id,
    pub name: Option<String>,
    pub address: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub length: Option<usize>,
    /// Only for scripts: all of its new text.
    pub script: Option<String>,
    /// Show it as a hexadecimal number.
    pub hex: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveEntry {
    pub id: Id,
    /// The entry to put it in, last. To the end of the table when left out.
    pub inside: Option<Id>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ids {
    /// With all that is inside them.
    pub ids: Vec<Id>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetComment {
    pub address: String,
    /// Beside the line. Left out: as it is. Empty: none.
    pub comment: Option<String>,
    /// Above the line: at the start of a function its name and arguments in the first line, then notes.
    pub header: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetField {
    /// The name of the type, made when it is not there yet.
    pub structure: String,
    /// Decimal, from the start of the object. A field that is there already is changed.
    pub offset: i64,
    pub name: String,
    /// `Byte`, `2 Bytes`, `4 Bytes`, `8 Bytes`, `Float`, `Double`, `Pointer`, `String`, `Unicode String` or
    /// `Array of byte`.
    #[serde(rename = "type")]
    pub kind: String,
    /// In bytes, for text and `Array of byte`.
    pub size: Option<u32>,
    /// For a pointer: the name of the type that it leads to.
    pub points_to: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckScript {
    pub script: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetValue {
    pub id: Id,
    /// As it is shown, or typed in the table.
    pub value: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetActive {
    pub id: Id,
    /// On: a script runs its [ENABLE], a value is held as it is now.
    pub on: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteMemory {
    pub address: String,
    /// `Byte`, `2 Bytes`, `4 Bytes`, `8 Bytes`, `Float`, `Double`, `String`, `Unicode String` or `Array of byte`.
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSpeed {
    /// 1 is normal, from 0.01 to 100.
    pub speed: f64,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopsAt {
    /// Right before the instruction at the address.
    Code,
    Writes,
    ReadsOrWrites,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddBreakpoint {
    pub address: String,
    pub at: StopsAt,
    /// Of a value: 1, 2, 4 or 8 bytes.
    pub size: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakpointId {
    pub breakpoint: u64,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Into,
    Over,
    /// Until the function returns.
    Out,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub kind: StepKind,
}
