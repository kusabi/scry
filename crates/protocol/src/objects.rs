//! Objects of the program: the types and globals that the table knows, and what is in an object.

use crate::{Address, ValueType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Changes to what is known. Each is one step of the table's history, and answers `Reply::Done`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ObjectDo {
    /// Without a name it gets one, such as `Unnamed 3`.
    AddType {
        name: String,
    },
    /// Everything that names the type follows.
    RenameType {
        id: u64,
        name: String,
    },
    RemoveType {
        id: u64,
    },
    /// A new field of a type without `field`. A type that is not there yet is made.
    EditField {
        of: String,
        field: Option<u64>,
        change: FieldEdit,
        /// A global that gets this type in the same step.
        global: Option<u64>,
    },
    RemoveField {
        id: u64,
    },
    /// A new global without `id`. A type that is not there yet is made.
    EditGlobal {
        id: Option<u64>,
        change: GlobalEdit,
    },
    RemoveGlobal {
        id: u64,
    },
    /// A new entry of the table for a place in an object, or for the end of a path to a value.
    AddPlace {
        /// Such as `[game.exe+10]+8`.
        way: String,
        name: String,
        /// One of `FIELD_TYPES`, or any that the table has.
        kind: String,
        /// In bytes, for text and bytes.
        size: u32,
    },
    /// Reads the program's code for the fixed pointers it uses, see `Request::Suggested`.
    Suggest,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FieldEdit {
    /// In hexadecimal.
    pub offset: String,
    pub name: String,
    /// One of `FIELD_TYPES`, or any that the table has.
    pub kind: String,
    /// In bytes.
    pub size: u32,
    /// The type at the other end of a pointer. Empty for a new one without a name.
    pub points_to: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GlobalEdit {
    pub name: String,
    /// Where it is: for a pointer, where the pointer is.
    pub address: String,
    /// The type of the object there, by name. Without one it is a plain value of `kind`.
    pub type_name: Option<String>,
    /// The object is not there, but where the pointer there leads.
    pub pointer: bool,
    pub kind: String,
    pub note: String,
}

/// Types that a field can have: their names, and sizes in bytes.
pub const FIELD_TYPES: [(&str, u32); 9] = [
    ("Byte", 1),
    ("2 Bytes", 2),
    ("4 Bytes", 4),
    ("8 Bytes", 8),
    ("Float", 4),
    ("Double", 8),
    ("Pointer", 8),
    ("String", 32),
    ("Array of byte", 16),
];

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct KnownView {
    pub types: Vec<TypeRow>,
    pub globals: Vec<GlobalRow>,
    /// What a field can be.
    pub kinds: Vec<FieldKind>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FieldKind {
    pub name: String,
    pub size: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct TypeRow {
    pub id: u64,
    pub name: String,
    /// It has the name it got by itself.
    pub unnamed: bool,
    pub fields: usize,
    /// The way to one of them that the table knows, such as `[game.exe+10]`.
    pub way: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GlobalRow {
    pub id: u64,
    pub name: String,
    /// Where it is, for `GlobalEdit::address`.
    pub address: String,
    /// The way to the object or value.
    pub way: String,
    /// The type of the object. None for a plain value.
    pub type_name: Option<String>,
    pub pointer: bool,
    /// Of a plain value.
    pub kind: String,
    pub value: Option<String>,
    pub note: String,
}

/// A fixed pointer that the program's code uses.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct SuggestedRow {
    pub way: String,
    pub place: String,
    pub uses: usize,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct SuggestedView {
    pub running: bool,
    pub rows: Vec<SuggestedRow>,
}

/// An object, beside others of its kind.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ObjectView {
    /// The type, if the table has it.
    pub type_id: Option<u64>,
    /// Bytes that are looked at.
    pub size: usize,
    /// The object itself, then the others that were asked for.
    pub columns: Vec<ObjectColumn>,
    pub lines: Vec<ObjectLine>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ObjectColumn {
    pub way: String,
    pub address: Option<Address>,
    /// Why it cannot be shown.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ObjectLine {
    /// From the start of the object, in bytes.
    pub offset: i64,
    /// The field, if the table knows it. Else the type is a guess from what is there.
    pub field: Option<u64>,
    pub name: String,
    pub kind: String,
    pub size: u32,
    /// The type that it points to, or that lies there.
    pub type_name: Option<String>,
    /// It holds a pointer to a place that there is: where that is in the first column.
    pub leads: Option<Address>,
    /// What is there in each column. None if it cannot be read.
    pub values: Vec<Option<String>>,
}

/// Which objects to read, from one of them on.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Follow {
    /// The first object. Empty to see only what its type has.
    pub way: String,
    pub type_name: String,
    /// How many steps away from it are read by themselves.
    pub levels: usize,
    /// Fields, by the way to them, that are followed or not whatever `levels` says.
    pub turned: HashMap<String, bool>,
    /// An object that several fields lead to comes once. Else once for each of them.
    pub once: bool,
}

/// One object of several, with the fields of its type.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ObjectNode {
    pub way: String,
    pub type_name: String,
    pub address: Option<Address>,
    /// Why it cannot be shown.
    pub problem: Option<String>,
    /// Steps away from the first one.
    pub level: usize,
    pub lines: Vec<WayLine>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct WayLine {
    /// Its `values` has one.
    pub line: ObjectLine,
    /// The way to the place.
    pub way: String,
    /// There is an object with fields at the other end, or in it.
    pub leads: bool,
    /// That object, by its number in the list, if it was followed.
    pub to: Option<usize>,
}

/// Looks for a value through the pointers of an object.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FindValue {
    /// The object.
    pub way: String,
    pub kind: ValueType,
    pub value: String,
    /// How many pointers away it may be. Up to 5.
    pub levels: usize,
    /// Looks only at these paths, found before.
    pub within: Option<Vec<Vec<i64>>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ValuePath {
    pub offsets: Vec<i64>,
    /// Such as `+10 → +8`.
    pub text: String,
    /// The whole way, for an entry of the table.
    pub way: String,
    pub value: Option<String>,
}
