//! What is asked of `scry-inspector`, and what it answers: one request a line on its standard input, one reply a line on
//! its output, as JSON. A reply is `Result<Answer, String>`.
//!
//! The words are those of any runtime: modules, classes, fields and code. An address is as the program has it. A
//! `table` is what the runtime knows a class by (for .NET its method table).

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub enum Request {
    /// The first one: which program, and what runs it.
    Open {
        pid: u32,
        /// The file of the runtime in the program: `clr.dll` or `coreclr.dll`.
        runtime: String,
        /// The name and base of each module of the program.
        modules: Vec<(String, u64)>,
    },
    /// The parts of the program, and what is loaded in them.
    Loaded,
    /// The classes of a module that the program uses.
    Classes {
        module: u64,
    },
    Class {
        table: u64,
    },
    /// Where the code of these methods of a module is, by their numbers in its file.
    Code {
        module: u64,
        tokens: Vec<u32>,
    },
    /// Something that changes when there is new code.
    CodeStamp,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Answer {
    Opened,
    Loaded {
        domains: Vec<u64>,
        modules: Vec<Module>,
    },
    /// The line of each class in its module's file, and its table.
    Classes(Vec<(u32, u64)>),
    Class(Class),
    /// The start and size of each, or none while it has no code.
    Code(Vec<Option<(u64, u64)>>),
    CodeStamp(Vec<(u64, u64, u64)>),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Module {
    pub address: u64,
    /// Where its file is in memory.
    pub image: u64,
    /// Made up while the program runs, so there is no file.
    pub made_up: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Class {
    pub module: u64,
    /// Its line in the module's file.
    pub line: u32,
    /// The table of what it is made from, or 0.
    pub parent: u64,
    /// Only its own, not those of its parent.
    pub fields: Vec<Field>,
    /// Where its static fields are: numbers, and references. 0: nowhere yet.
    pub statics: (u64, u64),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Field {
    /// Its line in the module's file.
    pub line: u32,
    /// The kind of value, as the file format numbers them.
    pub element: u32,
    /// From what every object begins with, or from where the static ones are.
    pub offset: u64,
    pub is_static: bool,
    pub per_thread: bool,
}
