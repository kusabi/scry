//! What a .NET assembly says about itself: its classes with their fields, by name. Mono and .NET both keep that part
//! of the file in memory. The layout is a standard, ECMA-335 partition II, the same in every version.

use super::code::{How, uses};
use crate::Memory;
use std::cell::Cell;
use std::collections::HashMap;

/// No assembly comes near these. Numbers from a game can be anything.
const MOST_BYTES: usize = 128 << 20;
const MOST_CLASSES: usize = 500_000;
const MOST_FIELDS: usize = 4_000_000;
const LONGEST: usize = 1024;
/// All names of one assembly together.
const MOST_LETTERS: usize = 256 << 20;
const DEEPEST: usize = 16;
const MOST_ARGS: usize = 64;
/// Of one method, and of all of one assembly.
const MOST_CODE: usize = 256 << 10;
const MOST_USES: usize = 4_000_000;

pub struct Assembly {
    pub name: String,
    pub classes: Vec<RawClass>,
}

pub struct RawClass {
    pub namespace: String,
    pub name: String,
    /// The class it is written inside of.
    pub outer: Option<usize>,
    pub parent: Option<Sig>,
    pub is_interface: bool,
    pub fields: Vec<RawField>,
    /// The line of the first of them in the file.
    pub first_field: u32,
    /// Without those behind a property or an event.
    pub methods: Vec<RawMethod>,
    pub properties: Vec<RawProperty>,
    pub interfaces: Vec<Sig>,
}

pub struct RawMethod {
    pub name: String,
    /// The number that the runtime knows it by.
    pub token: u32,
    /// Whether it is code of its own that the runtime can be asked to compile: not abstract, not native and without
    /// types of its own. Asked for anything else, the runtime may end the game.
    pub has_code: bool,
    pub is_static: bool,
    pub returns: Sig,
    pub args: Vec<(Sig, String)>,
    pub uses: Vec<RawUse>,
}

/// Something that the code of a method names.
#[derive(Clone, Debug, PartialEq)]
pub struct RawUse {
    pub how: How,
    /// None for a text.
    pub class: Option<Name>,
    /// The name of the member, or the text.
    pub name: String,
}

pub struct RawProperty {
    pub name: String,
    pub kind: Sig,
    pub is_static: bool,
    pub gets: bool,
    pub sets: bool,
    /// Of the methods behind it.
    pub uses: Vec<RawUse>,
}

pub struct RawField {
    pub name: String,
    pub is_static: bool,
    pub is_const: bool,
    /// What a constant is, as text.
    pub value: Option<String>,
    pub sig: Sig,
}

/// A type as the file has it.
#[derive(Clone, Debug, PartialEq)]
pub enum Sig {
    /// One of those with a number of their own, such as 8 for int.
    Simple(u8),
    Class {
        name: Name,
        is_value: bool,
    },
    Generic {
        name: Name,
        is_value: bool,
        with: Vec<Sig>,
    },
    Array(Box<Sig>),
    Pointer(Box<Sig>),
    /// Given by reference, as `ref` and `out` do.
    Ref(Box<Sig>),
    /// What stands for a type of the class, by its number.
    Var(usize),
    Unknown,
}

/// A class, maybe of another assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    /// None: the same one.
    pub assembly: Option<String>,
    /// With its namespace and the classes around it: `Game.Player/Stats`.
    pub path: String,
}

/// Tables by their number in the file.
mod table {
    pub const TYPE_REF: usize = 0x01;
    pub const TYPE_DEF: usize = 0x02;
    pub const FIELD: usize = 0x04;
    pub const METHOD: usize = 0x06;
    pub const CONSTANT: usize = 0x0b;
    pub const PARAM: usize = 0x08;
    pub const INTERFACE: usize = 0x09;
    pub const PROPERTY_MAP: usize = 0x15;
    pub const PROPERTY: usize = 0x17;
    pub const SEMANTICS: usize = 0x18;
    pub const TYPE_SPEC: usize = 0x1b;
    pub const ASSEMBLY: usize = 0x20;
    pub const ASSEMBLY_REF: usize = 0x23;
    pub const NESTED: usize = 0x29;
    pub const COUNT: usize = 0x2d;
}

/// What is in a column. The width of most depends on how long other tables are.
#[derive(Clone, Copy)]
enum Kind {
    Two,
    Four,
    Text,
    Guid,
    Blob,
    /// A line of this table.
    Row(usize),
    /// A line of one of these. So many bits say which.
    One(u32, &'static [usize]),
}
use Kind::*;

const TYPE_DEF_OR_REF: Kind = One(2, &[0x02, 0x01, 0x1b]);
const HAS_CONSTANT: Kind = One(2, &[0x04, 0x08, 0x17]);
const HAS_ATTRIBUTE: Kind = One(
    5,
    &[
        0x06, 0x04, 0x01, 0x02, 0x08, 0x09, 0x0a, 0x00, 0x0e, 0x17, 0x14, 0x11, 0x1a, 0x1b, 0x20, 0x23, 0x26, 0x27,
        0x28, 0x2a, 0x2c, 0x2b,
    ],
);
const HAS_MARSHAL: Kind = One(1, &[0x04, 0x08]);
const HAS_SECURITY: Kind = One(2, &[0x02, 0x06, 0x20]);
const MEMBER_PARENT: Kind = One(3, &[0x02, 0x01, 0x1a, 0x06, 0x1b]);
const HAS_SEMANTICS: Kind = One(1, &[0x14, 0x17]);
const METHOD: Kind = One(1, &[0x06, 0x0a]);
const FORWARDED: Kind = One(1, &[0x04, 0x06]);
const IMPLEMENTATION: Kind = One(2, &[0x26, 0x23, 0x27]);
const ATTRIBUTE_TYPE: Kind = One(3, &[0x06, 0x0a]);
const SCOPE: Kind = One(2, &[0x00, 0x1a, 0x23, 0x01]);
const TYPE_OR_METHOD: Kind = One(1, &[0x02, 0x06]);

const COLUMNS: [&[Kind]; table::COUNT] = [
    &[Two, Text, Guid, Guid, Guid],
    &[SCOPE, Text, Text],
    &[Four, Text, Text, TYPE_DEF_OR_REF, Row(0x04), Row(0x06)],
    &[Row(0x04)],
    &[Two, Text, Blob],
    &[Row(0x06)],
    &[Four, Two, Two, Text, Blob, Row(0x08)],
    &[Row(0x08)],
    &[Two, Two, Text],
    &[Row(0x02), TYPE_DEF_OR_REF],
    &[MEMBER_PARENT, Text, Blob],
    &[Two, HAS_CONSTANT, Blob],
    &[HAS_ATTRIBUTE, ATTRIBUTE_TYPE, Blob],
    &[HAS_MARSHAL, Blob],
    &[Two, HAS_SECURITY, Blob],
    &[Two, Four, Row(0x02)],
    &[Four, Row(0x04)],
    &[Blob],
    &[Row(0x02), Row(0x14)],
    &[Row(0x14)],
    &[Two, Text, TYPE_DEF_OR_REF],
    &[Row(0x02), Row(0x17)],
    &[Row(0x17)],
    &[Two, Text, Blob],
    &[Two, Row(0x06), HAS_SEMANTICS],
    &[Row(0x02), METHOD, METHOD],
    &[Text],
    &[Blob],
    &[Two, FORWARDED, Text, Row(0x1a)],
    &[Four, Row(0x04)],
    &[Four, Four],
    &[Four],
    &[Four, Two, Two, Two, Two, Four, Blob, Text, Text],
    &[Four],
    &[Four, Four, Four],
    &[Two, Two, Two, Two, Four, Blob, Text, Text, Blob],
    &[Four, Row(0x23)],
    &[Four, Four, Four, Row(0x23)],
    &[Four, Text, Blob],
    &[Four, Four, Text, Text, IMPLEMENTATION],
    &[Four, Four, Text, IMPLEMENTATION],
    &[Row(0x02), Row(0x02)],
    &[Two, Two, TYPE_OR_METHOD, Text],
    &[METHOD, Blob],
    &[Row(0x2a), TYPE_DEF_OR_REF],
];

fn number(bytes: &[u8], at: usize, size: usize) -> Option<usize> {
    let raw = bytes.get(at..at.checked_add(size)?)?;
    Some(raw.iter().rev().fold(0, |all, b| all << 8 | *b as usize))
}

/// The part with all names, from an assembly at this address: as it is in the file, or as Windows loads a program.
pub fn read_metadata(memory: &dyn Memory, base: u64) -> Option<(Vec<u8>, Places)> {
    let head = memory.read_vec(base, 0x40)?;
    let pe = number(&head, 0x3c, 4)? as u64;
    if !head.starts_with(b"MZ") || pe > 0x10000 {
        return None;
    }
    let coff = memory.read_vec(base + pe, 0x18)?;
    if !coff.starts_with(b"PE\0\0") {
        return None;
    }
    let (sections, optional) = (number(&coff, 6, 2)?.min(96), number(&coff, 0x14, 2)?);
    let rest = memory.read_vec(base + pe + 0x18, optional + sections * 0x28)?;
    let directories = if number(&rest, 0, 2)? == 0x20b { 0x70 } else { 0x60 };
    let cli = number(&rest, directories + 14 * 8, 4)? as u64;
    if cli == 0 || directories + 15 * 8 > optional {
        return None;
    }
    let in_file = |rva: u64| {
        (0..sections).find_map(|i| {
            let at = optional + i * 0x28;
            let [virtual_size, start, size, offset] = [8, 12, 16, 20].map(|k| number(&rest, at + k, 4));
            let (start, size) = (start? as u64, virtual_size?.max(size?) as u64);
            (start..start + size).contains(&rva).then(|| rva - start + offset.unwrap_or(0) as u64)
        })
    };
    let read = |place: &dyn Fn(u64) -> Option<u64>| {
        let header = memory.read_vec(base + place(cli)?, 16)?;
        let (rva, size) = (number(&header, 8, 4)? as u64, number(&header, 12, 4)?);
        let at = base + place(rva)?;
        // Before reading all of it.
        let is_it = memory.read_vec(at, 4)? == b"BSJB" && size <= MOST_BYTES;
        if is_it { memory.read_vec(at, size) } else { None }
    };
    let found = read(&in_file).map(|data| (data, true)).or_else(|| Some((read(&|rva| Some(rva))?, false)));
    let (data, is_file) = found?;
    let part = |i: usize| {
        let at = optional + i * 0x28;
        let [virtual_size, start, size, offset] = [8, 12, 16, 20].map(|k| number(&rest, at + k, 4).unwrap_or(0) as u64);
        (start, virtual_size.max(size), offset)
    };
    Some((data, Places { base, is_file, sections: (0..sections).map(part).collect() }))
}

/// Where the parts of an assembly are in memory.
pub struct Places {
    base: u64,
    is_file: bool,
    sections: Vec<(u64, u64, u64)>,
}

impl Places {
    /// The instructions of the method that the file says starts here.
    pub fn code(&self, memory: &dyn Memory, rva: u64) -> Option<Vec<u8>> {
        let at = if self.is_file {
            let inside = |(start, size, _): &&(u64, u64, u64)| (*start..start + size).contains(&rva);
            let (start, _, offset) = self.sections.iter().find(inside)?;
            self.base + rva - start + offset
        } else {
            self.base + rva
        };
        let first = memory.read_vec(at, 1)?[0];
        let (from, size) = match first & 3 {
            2 => (at + 1, usize::from(first >> 2)),
            3 => (at + 12, number(&memory.read_vec(at + 4, 4)?, 0, 4)?),
            _ => return None,
        };
        if size == 0 || size > MOST_CODE { None } else { memory.read_vec(from, size) }
    }
}

/// The streams and tables in it.
struct File<'a> {
    texts: &'a [u8],
    blobs: &'a [u8],
    /// The texts that are written in code.
    said: &'a [u8],
    tables: &'a [u8],
    rows: [usize; table::COUNT],
    /// Where each table starts, and how long one line of it is.
    places: [(usize, usize); table::COUNT],
    wide_texts: bool,
    wide_guids: bool,
    wide_blobs: bool,
    letters: Cell<usize>,
}

impl<'a> File<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let version = number(data, 12, 4)?;
        let mut at = 16usize.checked_add(version)?.checked_add(2)?;
        let count = number(data, at, 2)?;
        at += 2;
        let (mut texts, mut blobs, mut said, mut tables) = (&data[..0], &data[..0], &data[..0], None);
        for _ in 0..count.min(16) {
            let (from, size) = (number(data, at, 4)?, number(data, at + 4, 4)?);
            let name = data.get(at + 8..)?;
            let name = &name[..name.iter().take(32).position(|b| *b == 0)?];
            let part = data.get(from..from.checked_add(size)?)?;
            match name {
                b"#Strings" => texts = part,
                b"#Blob" => blobs = part,
                b"#US" => said = part,
                b"#~" => tables = Some(part),
                _ => {}
            }
            at += 8 + (name.len() + 1).next_multiple_of(4);
        }
        let tables = tables?;
        let sizes = number(tables, 6, 1)?;
        let there = number(tables, 8, 8)?;
        let mut rows = [0; table::COUNT];
        let mut at = 24;
        for i in 0..64 {
            if there >> i & 1 == 1 {
                *rows.get_mut(i)? = number(tables, at, 4)?;
                at += 4;
            }
        }
        // Then more that nobody uses.
        at += if sizes & 0x40 != 0 { 4 } else { 0 };
        let mut out = File {
            texts,
            blobs,
            said,
            tables,
            rows,
            places: [(0, 0); table::COUNT],
            wide_texts: sizes & 1 != 0,
            wide_guids: sizes & 2 != 0,
            wide_blobs: sizes & 4 != 0,
            letters: Cell::new(0),
        };
        for (i, columns) in COLUMNS.iter().enumerate() {
            let line = columns.iter().map(|kind| out.width(*kind)).sum();
            out.places[i] = (at, line);
            at = at.checked_add(rows[i].checked_mul(line)?)?;
        }
        let is_sound = at <= tables.len()
            && rows[table::TYPE_DEF] <= MOST_CLASSES
            && rows[table::FIELD] <= MOST_FIELDS
            && rows[table::METHOD] <= MOST_FIELDS
            && rows[table::PROPERTY] <= MOST_FIELDS;
        is_sound.then_some(out)
    }

    fn width(&self, kind: Kind) -> usize {
        let wide = |is_wide: bool| if is_wide { 4 } else { 2 };
        match kind {
            Two => 2,
            Four => 4,
            Text => wide(self.wide_texts),
            Guid => wide(self.wide_guids),
            Blob => wide(self.wide_blobs),
            Row(table) => wide(self.rows[table] > 0xffff),
            One(bits, tables) => {
                let most = tables.iter().map(|t| self.rows[*t]).max().unwrap_or(0);
                wide(most > 0xffff >> bits)
            }
        }
    }

    /// A number in a table. Lines count from 1.
    fn get(&self, table: usize, row: usize, column: usize) -> Option<usize> {
        if row == 0 || row > self.rows[table] {
            return None;
        }
        let (start, line) = self.places[table];
        let before: usize = COLUMNS[table][..column].iter().map(|kind| self.width(*kind)).sum();
        number(self.tables, start + (row - 1) * line + before, self.width(COLUMNS[table][column]))
    }

    /// The table and line that a column with several of them means.
    fn one(&self, table: usize, row: usize, column: usize) -> Option<(usize, usize)> {
        let One(bits, tables) = COLUMNS[table][column] else { return None };
        let value = self.get(table, row, column)?;
        Some((*tables.get(value & ((1 << bits) - 1))?, value >> bits))
    }

    fn text(&self, table: usize, row: usize, column: usize) -> Option<String> {
        let rest = self.texts.get(self.get(table, row, column)?..)?;
        let end = rest.iter().take(LONGEST).position(|b| *b == 0)?;
        self.letters.set(self.letters.get() + end);
        (self.letters.get() <= MOST_LETTERS).then(|| String::from_utf8_lossy(&rest[..end]).into_owned())
    }

    fn blob(&self, at: usize) -> Option<&'a [u8]> {
        let mut rest = self.blobs.get(at..)?;
        let size = packed(&mut rest)?;
        rest.get(..size)
    }

    /// The lines of another table that belong to this one: from its own first to that of the next. Empty when the
    /// file is not right about them.
    fn run(&self, of: usize, row: usize, column: usize, table: usize) -> std::ops::Range<usize> {
        let end = self.rows[table] + 1;
        let first = |row| if row > self.rows[of] { Some(end) } else { self.get(of, row, column) };
        match (first(row), first(row + 1)) {
            (Some(from), Some(to)) if from >= 1 && from <= to && to <= end => from..to,
            _ => 0..0,
        }
    }

    fn method(&self, outers: &[usize], row: usize) -> Option<RawMethod> {
        let mut rest = self.blob(self.get(table::METHOD, row, 4)?)?;
        let convention = take(&mut rest)?;
        if convention & 0x10 != 0 {
            packed(&mut rest)?;
        }
        let count = packed(&mut rest)?.min(MOST_ARGS);
        let returns = self.sig(outers, &mut rest, DEEPEST)?;
        let mut args = Vec::with_capacity(count);
        for _ in 0..count {
            args.push((self.sig(outers, &mut rest, DEEPEST)?, String::new()));
        }
        // Their names, by their place; some have no line.
        for param in self.run(table::METHOD, row, 5, table::PARAM).take(MOST_ARGS + 1) {
            let place = self.get(table::PARAM, param, 1)?;
            if let Some(arg) = place.checked_sub(1).and_then(|i| args.get_mut(i)) {
                arg.1 = self.text(table::PARAM, param, 2)?;
            }
        }
        let has_body = self.get(table::METHOD, row, 0)? != 0;
        // How it is made: 0 is IL, and the bit 0x1000 one of the runtime itself.
        let is_il = self.get(table::METHOD, row, 1)? & 0x1003 == 0;
        Some(RawMethod {
            token: 0x0600_0000 | row as u32,
            has_code: has_body && is_il && convention & 0x10 == 0,
            name: self.text(table::METHOD, row, 3)?,
            is_static: self.get(table::METHOD, row, 2)? & 0x10 != 0,
            returns,
            args,
            uses: Vec::new(),
        })
    }

    fn said(&self, at: usize) -> Option<String> {
        let mut rest = self.said.get(at..)?;
        let size = packed(&mut rest)?.min(2 * LONGEST);
        let units: Vec<u16> = rest.get(..size)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        self.letters.set(self.letters.get() + size);
        (self.letters.get() <= MOST_LETTERS).then(|| String::from_utf16_lossy(&units))
    }

    /// A class with its namespace and those around it.
    fn path(&self, outers: &[usize], row: usize, depth: usize) -> Option<String> {
        let name = self.text(table::TYPE_DEF, row, 1)?;
        match outers.get(row).copied().filter(|outer| *outer != 0) {
            Some(_) if depth == 0 => None,
            Some(outer) => Some(format!("{}/{name}", self.path(outers, outer, depth - 1)?)),
            None => Some(in_namespace(&self.text(table::TYPE_DEF, row, 2)?, &name)),
        }
    }

    fn referred(&self, row: usize, depth: usize) -> Option<Name> {
        let name = self.text(table::TYPE_REF, row, 1)?;
        match self.one(table::TYPE_REF, row, 0)? {
            (table::TYPE_REF, _) if depth == 0 => None,
            (table::TYPE_REF, outer) => {
                let outer = self.referred(outer, depth - 1)?;
                Some(Name { path: format!("{}/{name}", outer.path), ..outer })
            }
            (scope, at) => {
                let is_other = scope == table::ASSEMBLY_REF;
                let assembly = if is_other { Some(self.text(table::ASSEMBLY_REF, at, 6)?) } else { None };
                Some(Name { assembly, path: in_namespace(&self.text(table::TYPE_REF, row, 2)?, &name) })
            }
        }
    }

    fn class(&self, outers: &[usize], (table, row): (usize, usize)) -> Option<Name> {
        match table {
            table::TYPE_DEF => Some(Name { assembly: None, path: self.path(outers, row, DEEPEST)? }),
            table::TYPE_REF => self.referred(row, DEEPEST),
            _ => None,
        }
    }

    fn sig(&self, outers: &[usize], rest: &mut &[u8], depth: usize) -> Option<Sig> {
        let depth = depth.checked_sub(1)?;
        // Many fields may share a long one.
        self.letters.set(self.letters.get() + 8);
        if self.letters.get() > MOST_LETTERS {
            return None;
        }
        let named = |rest: &mut &[u8]| {
            let value = packed(rest)?;
            let table = *[table::TYPE_DEF, table::TYPE_REF].get(value & 3)?;
            self.class(outers, (table, value >> 2))
        };
        Some(match take(rest)? {
            kind @ (0x01..=0x0e | 0x16 | 0x18 | 0x19 | 0x1c) => Sig::Simple(kind),
            kind @ (0x11 | 0x12) => match named(rest) {
                Some(name) => Sig::Class { name, is_value: kind == 0x11 },
                None => Sig::Unknown,
            },
            0x15 => {
                let is_value = take(rest)? == 0x11;
                let name = named(rest)?;
                let count = packed(rest)?.min(64);
                let with = (0..count).map(|_| self.sig(outers, rest, depth)).collect::<Option<_>>()?;
                Sig::Generic { name, is_value, with }
            }
            // The number of dimensions follows, which nobody asks for.
            0x1d | 0x14 => Sig::Array(self.sig(outers, rest, depth)?.into()),
            0x0f => Sig::Pointer(self.sig(outers, rest, depth)?.into()),
            0x13 => Sig::Var(packed(rest)?),
            // Remarks such as `volatile`, with a class or without.
            0x1f | 0x20 => {
                packed(rest)?;
                self.sig(outers, rest, depth)?
            }
            // Given by reference.
            0x45 => self.sig(outers, rest, depth)?,
            0x10 => Sig::Ref(self.sig(outers, rest, depth)?.into()),
            // A type of the method, not of the class.
            0x1e => {
                packed(rest)?;
                Sig::Unknown
            }
            _ => Sig::Unknown,
        })
    }
}

fn in_namespace(namespace: &str, name: &str) -> String {
    if namespace.is_empty() { name.into() } else { format!("{namespace}.{name}") }
}

/// A constant of the file as text.
fn constant(kind: u8, blob: &[u8]) -> String {
    let bytes = |n: usize| -> Option<[u8; 8]> {
        let mut out = [0; 8];
        out[..n].copy_from_slice(blob.get(..n)?);
        Some(out)
    };
    let signed = |n: usize| bytes(n).map(|b| (i64::from_le_bytes(b) << (64 - 8 * n)) >> (64 - 8 * n));
    let text = match kind {
        0x02 => bytes(1).map(|b| (b[0] != 0).to_string()),
        0x03 => {
            bytes(2).and_then(|b| char::from_u32(u16::from_le_bytes([b[0], b[1]]) as u32)).map(|c| format!("'{c}'"))
        }
        0x04 => signed(1).map(|v| v.to_string()),
        0x06 => signed(2).map(|v| v.to_string()),
        0x08 => signed(4).map(|v| v.to_string()),
        0x0a => signed(8).map(|v| v.to_string()),
        0x05 => bytes(1).map(|b| b[0].to_string()),
        0x07 => bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]).to_string()),
        0x09 => bytes(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]).to_string()),
        0x0b => bytes(8).map(|b| u64::from_le_bytes(b).to_string()),
        0x0c => bytes(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).to_string()),
        0x0d => bytes(8).map(|b| f64::from_le_bytes(b).to_string()),
        0x0e => {
            let units: Vec<u16> = blob.as_chunks::<2>().0.iter().take(200).map(|c| u16::from_le_bytes(*c)).collect();
            Some(format!("\"{}\"", String::from_utf16_lossy(&units)))
        }
        0x12 => Some("null".into()),
        _ => None,
    };
    text.unwrap_or_default()
}

fn take(rest: &mut &[u8]) -> Option<u8> {
    let (first, others) = rest.split_first()?;
    *rest = others;
    Some(*first)
}

/// Numbers take one, two or four bytes there.
fn packed(rest: &mut &[u8]) -> Option<usize> {
    let first = take(rest)? as usize;
    let (more, mut value) = match first {
        0..0x80 => return Some(first),
        0x80..0xc0 => (1, first & 0x3f),
        _ => (3, first & 0x1f),
    };
    for _ in 0..more {
        value = value << 8 | take(rest)? as usize;
    }
    Some(value)
}

impl Assembly {
    /// None when it is not what the standard says. A single class or field that is not, is left out or `Unknown`.
    pub fn parse(data: &[u8], code: &dyn Fn(u64) -> Option<Vec<u8>>) -> Option<Assembly> {
        if !data.starts_with(b"BSJB") {
            return None;
        }
        let file = File::new(data)?;
        let count = file.rows[table::TYPE_DEF];
        // By its line, the line of the class around each.
        let mut outers = vec![0; count + 1];
        for row in 1..=file.rows[table::NESTED] {
            let (inner, outer) = (file.get(table::NESTED, row, 0)?, file.get(table::NESTED, row, 1)?);
            if outer <= count
                && let Some(place) = outers.get_mut(inner)
            {
                *place = outer;
            }
        }
        // The first field of a class. They end where those of the next one begin.
        let first = |row: usize| {
            if row > count { Some(file.rows[table::FIELD] + 1) } else { file.get(table::TYPE_DEF, row, 4) }
        };
        // By the line of a property, whether it can be read and written, and whether it is static. And the methods
        // that are behind one.
        let mut behind = vec![false; file.rows[table::METHOD] + 1];
        let mut can = vec![(false, false, false); file.rows[table::PROPERTY] + 1];
        for row in 1..=file.rows[table::SEMANTICS] {
            let (what, method) = (file.get(table::SEMANTICS, row, 0)?, file.get(table::SEMANTICS, row, 1)?);
            if let Some(is_behind) = behind.get_mut(method) {
                *is_behind = true;
            }
            if let Some((table::PROPERTY, at)) = file.one(table::SEMANTICS, row, 2)
                && let Some(can) = can.get_mut(at)
            {
                can.0 |= what & 2 != 0;
                can.1 |= what & 1 != 0;
                can.2 |= file.get(table::METHOD, method, 2).is_some_and(|flags| flags & 0x10 != 0);
            }
        }
        // By the line of a class.
        let mut interfaces: Vec<Vec<usize>> = vec![Vec::new(); count + 1];
        for row in 1..=file.rows[table::INTERFACE] {
            if let Some(list) = interfaces.get_mut(file.get(table::INTERFACE, row, 0)?) {
                list.push(row);
            }
        }
        let mut property_maps = vec![0; count + 1];
        for row in 1..=file.rows[table::PROPERTY_MAP] {
            if let Some(map) = property_maps.get_mut(file.get(table::PROPERTY_MAP, row, 0)?) {
                *map = row;
            }
        }
        // The values of constants, by the line of their field.
        let mut constants: HashMap<usize, String> = HashMap::new();
        for row in 1..=file.rows[table::CONSTANT].min(MOST_FIELDS) {
            if let Some((table::FIELD, field)) = file.one(table::CONSTANT, row, 1)
                && let Some(blob) = file.get(table::CONSTANT, row, 2).and_then(|at| file.blob(at))
                && let Some(kind) = file.get(table::CONSTANT, row, 0)
            {
                constants.insert(field, constant(kind as u8, blob));
            }
        }
        // A class, a parent or an interface.
        let kind_of = |(table, at): (usize, usize)| {
            if table != table::TYPE_SPEC {
                return Some(Sig::Class { name: file.class(&outers, (table, at))?, is_value: false });
            }
            let mut rest = file.blob(file.get(table::TYPE_SPEC, at, 0)?)?;
            file.sig(&outers, &mut rest, DEEPEST)
        };
        // Which class each field and method is of, and which property a method is behind.
        let mut field_of = vec![0; file.rows[table::FIELD] + 1];
        let mut method_of = vec![0; file.rows[table::METHOD] + 1];
        let (mut fields_to, mut methods_to) = (1, 1);
        for row in 1..=count {
            for (column, table, of, to) in
                [(4, table::FIELD, &mut field_of, &mut fields_to), (5, table::METHOD, &mut method_of, &mut methods_to)]
            {
                let run = file.run(table::TYPE_DEF, row, column, table);
                if run.start >= *to {
                    *to = run.end;
                    of[run].fill(row);
                }
            }
        }
        let mut accessor: HashMap<usize, (usize, bool)> = HashMap::new();
        let mut accessors: HashMap<usize, Vec<usize>> = HashMap::new();
        for row in 1..=file.rows[table::SEMANTICS] {
            if let (Some(what), Some(method), Some((table::PROPERTY, at))) = (
                file.get(table::SEMANTICS, row, 0),
                file.get(table::SEMANTICS, row, 1),
                file.one(table::SEMANTICS, row, 2),
            ) {
                accessor.insert(method, (at, what & 1 != 0));
                let list = accessors.entry(at).or_default();
                if list.len() < 4 {
                    list.push(method);
                }
            }
        }
        let mut classes = Vec::with_capacity(count);
        let mut done = 1;
        // Only ever up, or the same ones would be read again and again.
        let (mut methods_done, mut properties_done) = (1, 1);
        // What a number in the code means.
        let mut known: HashMap<(usize, usize), Option<Name>> = HashMap::new();
        let mut class_name = |of: (usize, usize)| {
            let find = || match kind_of(of)? {
                Sig::Class { name, .. } | Sig::Generic { name, .. } => Some(name),
                _ => None,
            };
            known.entry(of).or_insert_with(find).clone()
        };
        let mut uses_left = MOST_USES;
        let mut uses_of = |method: usize| -> Vec<RawUse> {
            let rva = file.get(table::METHOD, method, 0).filter(|rva| *rva != 0);
            let Some(code) = rva.filter(|_| uses_left > 0).and_then(|rva| code(rva as u64)) else { return Vec::new() };
            let mut out: Vec<RawUse> = Vec::new();
            for (how, token) in uses(&code) {
                let (table, mut row) = ((token >> 24) as usize, (token & 0xff_ffff) as usize);
                let found = if how == How::Text {
                    file.said(row).map(|text| RawUse { how, class: None, name: text })
                } else {
                    let mut table = table;
                    // A method with types of its own.
                    if table == 0x2b {
                        let Some(of) = file.one(0x2b, row, 0) else { continue };
                        (table, row) = of;
                    }
                    let (of, mut name) = match table {
                        table::FIELD => (field_of.get(row).map(|c| (table::TYPE_DEF, *c)), file.text(table, row, 1)),
                        table::METHOD => (method_of.get(row).map(|c| (table::TYPE_DEF, *c)), file.text(table, row, 3)),
                        // A member of another file, or of a generic type.
                        0x0a => (file.one(0x0a, row, 0), file.text(0x0a, row, 1)),
                        _ => continue,
                    };
                    let mut how = how;
                    // A call of what is behind a property is a use of the property.
                    if how == How::Call {
                        let own = accessor.get(&row).filter(|_| table == table::METHOD);
                        if let Some((property, is_set)) = own {
                            how = if *is_set { How::Write } else { How::Read };
                            name = file.text(table::PROPERTY, *property, 1);
                        } else if table == 0x0a
                            && let Some(rest) = name.as_deref().and_then(|n| n.strip_prefix("get_"))
                        {
                            (how, name) = (How::Read, Some(rest.to_string()));
                        } else if table == 0x0a
                            && let Some(rest) = name.as_deref().and_then(|n| n.strip_prefix("set_"))
                        {
                            (how, name) = (How::Write, Some(rest.to_string()));
                        } else if name.as_deref().is_some_and(|n| n.starts_with('.')) {
                            continue;
                        }
                    }
                    let class = of.and_then(&mut class_name);
                    class.zip(name).map(|(class, name)| RawUse { how, class: Some(class), name })
                };
                if let Some(found) = found
                    && uses_left > 0
                    && !out.contains(&found)
                    && out.len() < 2000
                {
                    uses_left -= 1;
                    out.push(found);
                }
            }
            out
        };
        for row in 1..=count {
            let (from, to) = (first(row)?, first(row + 1)?);
            // They only ever go up, or the same ones would be read again and again.
            if from < done || to < from || to > file.rows[table::FIELD] + 1 {
                return None;
            }
            done = to;
            let mut fields = Vec::with_capacity(to - from);
            for field in from..to {
                let flags = file.get(table::FIELD, field, 0)?;
                let blob = file.get(table::FIELD, field, 2).and_then(|at| file.blob(at));
                // 6 says that it is a field.
                let mut rest = blob.and_then(|b| b.strip_prefix(&[6])).unwrap_or_default();
                fields.push(RawField {
                    name: file.text(table::FIELD, field, 1)?,
                    is_static: flags & 0x10 != 0,
                    is_const: flags & 0x40 != 0,
                    value: constants.get(&field).cloned(),
                    sig: file.sig(&outers, &mut rest, DEEPEST).unwrap_or(Sig::Unknown),
                });
            }
            let parent = file.one(table::TYPE_DEF, row, 3).filter(|(_, at)| *at != 0).and_then(kind_of);
            let mut methods = Vec::new();
            let run = file.run(table::TYPE_DEF, row, 5, table::METHOD);
            if run.start >= methods_done {
                methods_done = run.end;
                let own = run.filter(|method| !behind[*method]);
                methods.extend(own.filter_map(|method| {
                    let found = file.method(&outers, method)?;
                    Some(RawMethod { uses: uses_of(method), ..found })
                }));
            }
            let mut properties = Vec::new();
            if property_maps[row] != 0 {
                let run = file.run(table::PROPERTY_MAP, property_maps[row], 1, table::PROPERTY);
                if run.start >= properties_done {
                    properties_done = run.end;
                    for at in run {
                        let blob = file.get(table::PROPERTY, at, 2).and_then(|b| file.blob(b));
                        // 8 says that it is a property, then how many it takes, then what it is.
                        let mut rest = blob.unwrap_or_default();
                        let is_one = take(&mut rest).is_some_and(|b| b & 0x0f == 8) && packed(&mut rest).is_some();
                        let kind = is_one.then(|| file.sig(&outers, &mut rest, DEEPEST)).flatten();
                        let (gets, sets, is_static) = can[at];
                        properties.push(RawProperty {
                            name: file.text(table::PROPERTY, at, 1)?,
                            kind: kind.unwrap_or(Sig::Unknown),
                            is_static,
                            gets,
                            sets,
                            uses: accessors.get(&at).into_iter().flatten().flat_map(|m| uses_of(*m)).collect(),
                        });
                    }
                }
            }
            let implemented = interfaces[row].iter().filter_map(|at| file.one(table::INTERFACE, *at, 1));
            let interfaces = implemented.filter_map(kind_of).collect();
            classes.push(RawClass {
                namespace: file.text(table::TYPE_DEF, row, 2)?,
                name: file.text(table::TYPE_DEF, row, 1)?,
                outer: (outers[row] != 0).then(|| outers[row] - 1),
                parent,
                is_interface: file.get(table::TYPE_DEF, row, 0)? & 0x20 != 0,
                fields,
                first_field: from as u32,
                methods,
                properties,
                interfaces,
            });
        }
        Some(Assembly { name: file.text(table::ASSEMBLY, 1, 7)?, classes })
    }
}

#[cfg(test)]
mod tests {
    use super::constant;

    #[test]
    fn constants_read_as_text() {
        assert_eq!(constant(0x08, &[0xfe, 0xff, 0xff, 0xff]), "-2");
        assert_eq!(constant(0x04, &[0x80]), "-128");
        assert_eq!(constant(0x09, &[1, 0, 0, 0x80]), "2147483649");
        assert_eq!(constant(0x02, &[1]), "true");
        assert_eq!(constant(0x0e, &[b'h', 0, b'i', 0]), "\"hi\"");
        assert_eq!(constant(0x08, &[1]), "", "too short");
    }
}
