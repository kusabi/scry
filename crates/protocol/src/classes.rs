//! The classes a program was built with: those of Mono, which Unity games use, and of .NET.

use crate::Address;
use serde::{Deserialize, Serialize};

/// A class, by what stays the same when all is read again.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassName {
    /// The file it is from.
    pub file: String,
    /// With its namespace.
    pub name: String,
    /// How many other types it is made for.
    pub generics: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClassDo {
    /// Reads them again. By itself that happens when the program loads more.
    Read,
    /// Adds a static field to the table, as an entry with its name and type. It may be of a
    /// parent of the class.
    AddEntry {
        class: ClassName,
        field: String,
    },
    /// Makes a type of the table from a class.
    AddType {
        class: ClassName,
    },
    /// Puts a few instructions of Scry into the program, which it runs to compile a method. The
    /// user has to know that an anti-cheat may notice, and `accepted` says so.
    AttachCollector {
        accepted: bool,
    },
    DetachCollector,
    /// Has the program compile a method, attaching the collector first if need be.
    Compile {
        class: ClassName,
        method: u32,
    },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassesView {
    /// What the program is made with, such as `Unity Mono`. Empty if it has no such classes.
    pub title: String,
    pub reading: bool,
    pub problem: Option<String>,
    /// Whether there is a collector for it, to compile methods with.
    pub compiles: bool,
    pub collector: bool,
    /// Whether the user has accepted what the collector risks.
    pub accepted: bool,
    /// Classes that there are.
    pub total: usize,
    /// Those that fit, and the first of them.
    pub count: usize,
    pub rows: Vec<ClassHit>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassHit {
    pub class: ClassName,
    /// `Class`, `Struct`, `Enum`, `Interface` or `Delegate`.
    pub kind: String,
    /// The field or method that was found, if it is not the class itself.
    pub member: Option<String>,
    /// The text in the code of that method.
    pub text: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClassView {
    pub class: ClassName,
    /// What `ClassDo::AddType` calls the type that it makes.
    pub type_name: String,
    pub kind: String,
    /// What it is made from, the closest first.
    pub parents: Vec<ClassRef>,
    pub interfaces: Vec<ClassRef>,
    /// Classes made from it.
    pub children: Vec<ClassRef>,
    pub fields: Vec<ClassField>,
    pub properties: Vec<ClassProperty>,
    pub methods: Vec<ClassMethod>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassRef {
    pub text: String,
    /// None if it was not read.
    pub class: Option<ClassName>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClassField {
    pub name: String,
    pub kind: ClassRef,
    /// The class that has it: this one, or one of its parents.
    pub of: String,
    pub owner: ClassName,
    /// From the start of each object, in hexadecimal.
    pub offset: Option<String>,
    /// There is one for all: where it is, and how to write that in an entry.
    pub address: Option<Address>,
    pub way: Option<String>,
    pub value: Option<String>,
    /// Why it has no place, or that it is a constant.
    pub note: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassProperty {
    pub name: String,
    pub kind: String,
    /// `get`, `set` or both.
    pub access: String,
    /// What its code names.
    pub uses: Vec<ClassUse>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClassMethod {
    /// Its number in the file.
    pub id: u32,
    pub name: String,
    pub signature: String,
    /// Where its code is, once it was compiled.
    pub address: Option<Address>,
    /// Why it cannot be compiled.
    pub no_code: Option<String>,
    /// What its code names.
    pub uses: Vec<ClassUse>,
}

/// Something that the code of a method names, or code that names a member.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ClassUse {
    /// `calls`, `reads`, `writes`, `makes` or `text`.
    pub how: String,
    pub text: String,
    pub class: Option<ClassName>,
}
