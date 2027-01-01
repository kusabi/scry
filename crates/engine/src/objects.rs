//! What the table knows of the program's objects, and what is in one of them.

use crate::table::step;
use crate::{Engine, Own, convert, follow, process};
use scry_core::Memory;
use scry_core::address::describe;
use scry_core::find_value::{self, Path, find, holds};
use scry_core::process::Process;
use scry_core::value::{Style, ValueType};
use scry_protocol::{
    Address, FIELD_TYPES, FieldKind, FindValue, GlobalEdit, GlobalRow, KnownView, ObjectColumn, ObjectDo, ObjectLine,
    ObjectView, Reply, Request, SuggestedRow, SuggestedView, TypeRow, ValuePath,
};
use scry_session::{
    Action, FieldChange, GLOBALS, GlobalChange, Session, UNKNOWN, field_type, is_unnamed, named_type, type_of,
};
use scry_table::{Field, NodeId, Place};
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

/// So much of an object is looked at when nothing is known of its size, and at most.
const USUAL: usize = 0x100;
const MOST: usize = 0x4000;
/// What may follow the last field that is known.
const AFTER: usize = 0x20;
/// Objects to compare at once.
const MOST_COLUMNS: usize = 8;
/// Lines of a field that is a list.
const MOST_ITEMS: i64 = 256;
/// How much of each object a search for a value looks at, and how deep it may go.
const SPAN: usize = 0x400;
const MOST_LEVELS: usize = 5;
/// Suggested globals, the most used ones.
const SUGGESTED: usize = 200;

/// What a global is, by the comment at its address: its type first, then notes.
struct Global {
    entry: NodeId,
    name: String,
    /// None for a plain value.
    type_name: Option<String>,
    is_pointer: bool,
    note: String,
}

fn id(node: NodeId) -> u64 {
    u64::from(node.number())
}

fn node(session: &Session, id: u64) -> Result<NodeId, String> {
    crate::rows::entry(&session.table, id)
}

/// An address as text, the same for all ways to write it.
fn plain(address: &str) -> String {
    address.replace('"', "").to_lowercase()
}

/// The entries with an address in the top group of the globals.
fn global_entries(session: &Session) -> Vec<(NodeId, String)> {
    let table = &session.table;
    let groups = table.entries(None).into_iter().filter(|e| table.description(*e) == GLOBALS);
    let mut stack: Vec<NodeId> = groups.flat_map(|g| table.entries(Some(g))).collect();
    let mut out = Vec::new();
    while let Some(entry) = stack.pop() {
        if table.value(entry, "Address").is_some() {
            out.push((entry, table.description(entry)));
        } else {
            stack.extend(table.entries(Some(entry)));
        }
    }
    out.sort_by_cached_key(|g| g.1.to_lowercase());
    out
}

fn globals(session: &mut Session) -> Vec<Global> {
    let entries = global_entries(session);
    if entries.is_empty() {
        return Vec::new();
    }
    let types: Vec<String> = session.table.structures().into_iter().map(|(_, name)| name).collect();
    let comments = session.comments();
    // For when there is no program to look the addresses up in.
    let texts: HashMap<String, String> =
        session.table.comments().into_iter().map(|c| (plain(&c.address), c.comment)).collect();
    let mut out = Vec::new();
    for (entry, name) in entries {
        let text = match session.address(entry) {
            Ok(at) => comments.get(&at).map(|c| c.comment.clone()),
            Err(_) => session.table.value(entry, "Address").and_then(|a| texts.get(&plain(&a)).cloned()),
        };
        let text = text.unwrap_or_default();
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let first = first.trim();
        let word = first.trim_end_matches('*').trim();
        let is_pointer = first.ends_with('*');
        let is_word = !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || "_:<>.".contains(c));
        let is_type = types.iter().any(|t| t == word) || word == UNKNOWN || is_pointer && is_word;
        out.push(Global {
            entry,
            name,
            type_name: is_type
                .then(|| if is_unnamed(word) && !types.iter().any(|t| t == word) { UNKNOWN } else { word }.into()),
            is_pointer: is_type && is_pointer,
            note: if is_type { rest.trim_end() } else { text.trim_end() }.to_string(),
        });
    }
    out
}

/// The way to an entry itself, the same in every run as far as the table knows one.
fn way_of(session: &mut Session, entry: NodeId) -> String {
    let own = session.table.value(entry, "Address").unwrap_or_default().trim().to_string();
    if own.starts_with(['+', '-']) {
        return session.address(entry).map_or(own, |at| format!("{at:X}"));
    }
    // The file has them the other way round.
    session.table.offsets(entry).into_iter().rev().fold(own, |way, offset| match offset.trim().strip_prefix('-') {
        Some(offset) => format!("[{way}]-{offset}"),
        None => format!("[{way}]+{}", offset.trim().trim_start_matches('+')),
    })
}

pub fn known(session: &mut Session) -> KnownView {
    let mut rows = Vec::new();
    for global in globals(session) {
        let way = way_of(session, global.entry);
        rows.push(GlobalRow {
            id: id(global.entry),
            name: global.name,
            address: way.replace('"', ""),
            way: if global.is_pointer { format!("[{way}]") } else { way },
            pointer: global.is_pointer,
            kind: session.entry_change(global.entry).var_type,
            value: if global.type_name.is_some() { None } else { session.read_value(global.entry) },
            type_name: global.type_name,
            note: global.note,
        });
    }
    let mut types = session.table.structures();
    // "Unnamed 10" comes after "Unnamed 9".
    types.sort_by_cached_key(|(_, name)| (if is_unnamed(name) { name.len() } else { 0 }, name.to_lowercase()));
    let row = |(structure, name): (NodeId, String)| TypeRow {
        id: id(structure),
        unnamed: is_unnamed(&name),
        fields: session.table.fields(structure).len(),
        way: rows.iter().find(|g| g.type_name.as_ref() == Some(&name)).map(|g| g.way.clone()),
        name,
    };
    let kinds = FIELD_TYPES.iter().map(|(name, size)| FieldKind { name: name.to_string(), size: *size }).collect();
    KnownView { types: types.into_iter().map(row).collect(), globals: rows, kinds }
}

/// Memory that is in use, to tell a pointer from a number. Looked up again every few seconds.
#[derive(Default)]
pub struct Places {
    ranges: Vec<(u64, u64)>,
    looked: Option<(Instant, u64)>,
}

impl Places {
    pub fn refresh(&mut self, session: &Session, process: &Process) {
        let is_old = |(at, revision): &(Instant, u64)| {
            at.elapsed() > Duration::from_secs(5) || *revision != session.process_revision
        };
        if self.looked.as_ref().is_none_or(is_old) {
            self.looked = Some((Instant::now(), session.process_revision));
            self.ranges = process.regions().iter().map(|r| (r.base, r.base + r.size)).collect();
            self.ranges.sort_unstable();
        }
    }

    fn holds(&self, address: u64) -> bool {
        let after = self.ranges.partition_point(|r| r.0 <= address);
        after > 0 && address < self.ranges[after - 1].1
    }
}

/// The most likely type of what starts with these bytes, and its size.
fn guess(bytes: &[u8], offset: i64, pointer_size: usize, places: &Places) -> (&'static str, usize) {
    let part = |n: usize| {
        let mut out = [0; 8];
        out[..n].copy_from_slice(&bytes[..n]);
        u64::from_le_bytes(out)
    };
    if bytes.len() >= pointer_size && offset % pointer_size as i64 == 0 {
        let to = part(pointer_size);
        if to > 0x10000 && places.holds(to) {
            return ("Pointer", pointer_size);
        }
    }
    if bytes.len() >= 8 && bytes[..8].iter().all(|b| (0x20..0x7f).contains(b)) {
        return ("String", 8);
    }
    if bytes.len() < 4 {
        return ("Byte", 1);
    }
    // Whole numbers kept as a double leave the end of it empty, which two floats seldom do.
    let double = if bytes.len() >= 8 { f64::from_bits(part(8)) } else { 0.0 };
    if offset % 8 == 0 && (1e-3..1e12).contains(&double.abs()) && part(8) & 0xffff_ffff_ffff == 0 {
        return ("Double", 8);
    }
    let float = f32::from_bits(part(4) as u32);
    // Whole numbers of a sensible size are tiny as a float, and the other way round.
    if float != 0.0 && (1e-4..1e7).contains(&float.abs()) { ("Float", 4) } else { ("4 Bytes", 4) }
}

/// The memory of one object.
pub struct Column {
    bytes: Vec<u8>,
    failed: Vec<Range<usize>>,
}

impl Column {
    /// None if nothing of it can be read.
    pub fn read(process: &Process, at: u64, size: usize) -> Option<Column> {
        let mut bytes = vec![0; size];
        let failed = process.read_parts(at, &mut bytes);
        (failed.first() != Some(&(0..size))).then_some(Column { bytes, failed })
    }
}

/// Something at a place: a field, or a guess.
pub struct Spot {
    field: Option<u64>,
    offset: i64,
    size: usize,
    name: String,
    kind: String,
    type_name: Option<String>,
    read: Option<(ValueType, Style)>,
}

fn spots_of(field: &Field, size_of: &dyn Fn(&str) -> Option<usize>, pointer_size: usize) -> Vec<Spot> {
    let nested = field.nested.then(|| field.child.as_deref().and_then(size_of)).flatten();
    let size = nested.unwrap_or(field.size as usize).max(1);
    let count = i64::from(field.repeat).clamp(1, MOST_ITEMS);
    let item = |i: i64| Spot {
        field: Some(id(field.node)),
        offset: field.offset + i * size as i64,
        size,
        name: if count > 1 { format!("{}[{i}]", field.description) } else { field.description.clone() },
        kind: field.custom.clone().unwrap_or_else(|| field.var_type.clone()),
        type_name: field.child.clone(),
        // Text may be shorter than what it was given.
        read: field_type(field, pointer_size).filter(|k| !field.nested && k.0.size() <= size),
    };
    (0..count).map(item).collect()
}

/// A value as it is easiest to read.
fn shown(session: &Session, kind: (ValueType, Style), bytes: &[u8]) -> String {
    let text = kind.0.format(bytes, kind.1);
    if !matches!(kind.0, ValueType::Pointer { .. }) {
        return text;
    }
    match u64::from_str_radix(&text, 16) {
        Ok(0) => "nothing".into(),
        Ok(to) => session.place(to),
        Err(_) => text,
    }
}

fn pointer_at(bytes: &[u8]) -> u64 {
    let mut all = [0; 8];
    all[..bytes.len().min(8)].copy_from_slice(&bytes[..bytes.len().min(8)]);
    u64::from_le_bytes(all)
}

pub fn size_of_type(session: &Session, name: &str, depth: usize) -> Option<usize> {
    let structure = session.find_structure(name)?;
    let fields = session.table.fields(structure);
    let end = |f: &Field| {
        let size = f.nested.then_some(f.child.as_deref()).flatten().filter(|_| depth < 4);
        let size = size.and_then(|child| size_of_type(session, child, depth + 1)).unwrap_or(f.size as usize);
        (f.offset.max(0) as usize).saturating_add(size.saturating_mul((f.repeat as usize).max(1)))
    };
    Some(fields.iter().map(end).max().unwrap_or(0))
}

/// The places of all fields, in the order in which they lie.
pub fn all_spots(session: &Session, fields: &[Field], pointer_size: usize) -> Vec<Spot> {
    let size_of = |name: &str| size_of_type(session, name, 1);
    let mut spots: Vec<Spot> =
        fields.iter().filter(|f| f.offset >= 0).flat_map(|f| spots_of(f, &size_of, pointer_size)).collect();
    spots.sort_by_key(|s| s.offset);
    spots
}

/// What is at a place, in each of the objects.
pub fn line_of(session: &Session, places: &Places, spot: Spot, columns: &[Option<Column>]) -> ObjectLine {
    let part = spot.offset as usize..spot.offset as usize + spot.size;
    let bytes = |column: &Option<Column>| {
        let column = column.as_ref()?;
        let is_there = !column.failed.iter().any(|f| f.start < part.end && part.start < f.end);
        column.bytes.get(part.clone()).filter(|_| is_there).map(<[u8]>::to_vec)
    };
    let value = |column: &Option<Column>| {
        let bytes = bytes(column)?;
        Some(match spot.read {
            Some(kind) => shown(session, kind, &bytes),
            None => format!("{} bytes", spot.size),
        })
    };
    let leads = columns.first().and_then(bytes).filter(|_| spot.kind == "Pointer");
    ObjectLine {
        values: columns.iter().map(value).collect(),
        leads: leads.map(|b| pointer_at(&b)).filter(|to| places.holds(*to)).map(Address),
        offset: spot.offset,
        field: spot.field,
        name: spot.name,
        kind: spot.kind,
        size: spot.size as u32,
        type_name: spot.type_name,
    }
}

pub fn look_at(
    own: &mut Own,
    session: &mut Session,
    ways: &[String],
    type_name: Option<&str>,
    size: Option<usize>,
) -> Result<ObjectView, String> {
    let structure = type_name.and_then(|name| session.find_structure(name));
    let fields = structure.map(|s| session.table.fields(s)).unwrap_or_default();
    let known = type_name.and_then(|name| size_of_type(session, name, 0)).filter(|size| *size > 0);
    let size = size.unwrap_or_else(|| known.map_or(USUAL, |size| size + AFTER)).clamp(8, MOST);
    let mut view = ObjectView { type_id: structure.map(id), size, ..ObjectView::default() };
    let process = session.process.clone();
    let pointer_size = process.as_ref().map_or(8, |p| p.pointer_size());
    let mut columns: Vec<Option<Column>> = Vec::new();
    for way in ways.iter().take(MOST_COLUMNS) {
        let found = match &process {
            _ if way.trim().is_empty() => Err("say where it is".into()),
            None => Err("attach to a program to see it".into()),
            Some(process) => session.eval(way).and_then(|at| {
                let column = Column::read(process, at, size).ok_or_else(|| format!("{at:X} cannot be read"))?;
                Ok((at, column))
            }),
        };
        let (address, problem, column) = match found {
            Ok((at, column)) => (Some(Address(at)), None, Some(column)),
            Err(why) => (None, Some(crate::sentence(why)), None),
        };
        view.columns.push(ObjectColumn { way: way.clone(), address, problem });
        columns.push(column);
    }
    if let Some(process) = &process {
        own.places.refresh(session, process);
    }
    let mut spots = all_spots(session, &fields, pointer_size);
    // What is most likely between those that are known.
    let there: Vec<&Column> = columns.iter().flatten().take(4).collect();
    let mut gaps = Vec::new();
    let mut at = 0;
    for next in spots.iter().map(|s| (s.offset as usize, s.size)).chain([(size, 0)]) {
        while at < next.0.min(size) && !there.is_empty() {
            let room = next.0.min(size) - at;
            let all = there.iter().map(|c| guess(&c.bytes[at..at + room.min(8)], at as i64, pointer_size, &own.places));
            let all: Vec<_> = all.filter(|g| g.1 <= room).collect();
            // What several objects agree on is a safer guess than one of them.
            let best = all.iter().find(|g| g.0 != "4 Bytes").or(all.first()).copied();
            let small = if at % 2 == 0 && room >= 2 { ("2 Bytes", 2) } else { ("Byte", 1) };
            let (kind, len) = best.filter(|_| at % 4 == 0 && room >= 4).unwrap_or(small);
            let read = match kind {
                "Pointer" => Some(ValueType::Pointer { size: pointer_size }),
                "String" => Some(ValueType::Text { len, wide: false, stop_at_zero: true }),
                _ => named_type(kind),
            };
            gaps.push(Spot {
                field: None,
                offset: at as i64,
                size: len,
                name: String::new(),
                kind: kind.into(),
                type_name: None,
                read: read.map(|kind| (kind, Style::default())),
            });
            at += len;
        }
        at = at.max(next.0 + next.1);
    }
    spots.extend(gaps);
    spots.sort_by_key(|s| s.offset);
    view.lines = spots.into_iter().map(|spot| line_of(session, &own.places, spot, &columns)).collect();
    Ok(view)
}

fn global_change(edit: GlobalEdit, session: &Session) -> GlobalChange {
    let star = if edit.pointer { "*" } else { "" };
    let first = edit.type_name.as_deref().map(str::trim).map(|name| match name {
        "" => format!("{UNKNOWN}{star}"),
        name => format!("{name}{star}"),
    });
    let note = edit.note.trim_end();
    let is_64 = session.process.as_ref().is_none_or(|p| p.is_64);
    let pointer = if is_64 { "8 Bytes" } else { "4 Bytes" };
    GlobalChange {
        name: edit.name,
        address: Some(edit.address.trim().to_string()).filter(|a| !a.is_empty()),
        var_type: if first.is_some() && edit.pointer { pointer.into() } else { edit.kind },
        comment: match first {
            Some(first) if note.is_empty() => first,
            Some(first) => format!("{first}\n{note}"),
            None => note.into(),
        },
    }
}

/// A new entry of the table, as one step of its history.
fn add_place(session: &mut Session, way: &str, name: String, kind: &str, size: u32) -> Result<(), String> {
    let pointer_size = process(session)?.pointer_size();
    // The table has no type for pointers: they are whole numbers shown in hexadecimal.
    let (kind, display) = match kind {
        "Pointer" if pointer_size == 8 => ("8 Bytes", "hexadecimal"),
        "Pointer" => ("4 Bytes", "hexadecimal"),
        other => (other, ""),
    };
    let (core, style) = type_of(kind, size, display, pointer_size)
        .ok_or_else(|| format!("an entry of the table cannot be of the type {kind}"))?;
    let (base, offsets) = crate::table::path(session, way)?;
    step(session, |session| {
        let entry = crate::scans::add(session, &base, &offsets, Place::Inside(None))?;
        let mut change = session.entry_change(entry);
        convert::set_format(&mut change, convert::format_of(core, style, false), size as usize);
        change.description = name;
        session.apply(Action::EditEntry { entry, change: Box::new(change) })
    })
}

/// An offset in hexadecimal, with a sign if it likes.
fn offset(text: &str) -> Result<i64, String> {
    scry_protocol::parse_offset(text).map_err(|e| e.to_string())
}

impl Engine {
    pub(crate) fn object_request(&self, request: Request) -> Result<Reply, String> {
        if let Request::FindValue(wish) = request {
            return self.find_value(wish).map(Reply::FindValue);
        }
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        let what = match request {
            Request::Known => return Ok(Reply::Known(known(session))),
            Request::Suggested => {
                let code = &session.game_code;
                let row = |(at, uses): &(u64, usize)| SuggestedRow {
                    way: format!("[{}]", describe(*at, &session.modules)),
                    place: session.place(*at),
                    uses: *uses,
                };
                let rows = code.pointers.iter().take(SUGGESTED).map(row).collect();
                return Ok(Reply::Suggested(SuggestedView { running: code.is_running(), rows }));
            }
            Request::LookAt { ways, type_name, size } => {
                return look_at(&mut own, session, &ways, type_name.as_deref(), size).map(Reply::LookAt);
            }
            Request::Follow(wish) => return follow::follow(&mut own, session, &wish).map(Reply::Follow),
            Request::Object(what) => what,
            _ => return Err("that is not about objects".into()),
        };
        let action = match what {
            ObjectDo::AddType { name } => Action::AddStructure {
                name: match name.trim() {
                    "" => session.unnamed(1).remove(0),
                    name => name.into(),
                },
            },
            ObjectDo::RenameType { id, name } => Action::RenameStructure { structure: node(session, id)?, name },
            ObjectDo::RemoveType { id } => Action::RemoveStructure(node(session, id)?),
            ObjectDo::EditField { of, field, change, global } => {
                let field = field.map(|id| node(session, id)).transpose()?;
                let mut made = Vec::new();
                let points_to = change.points_to.map(|name| match name.trim() {
                    "" => {
                        made = session.unnamed(1);
                        made[0].clone()
                    }
                    name => name.to_string(),
                });
                let new = FieldChange {
                    offset: offset(&change.offset)?,
                    var_type: change.kind,
                    size: change.size,
                    description: change.name,
                    points_to,
                };
                step(session, |session| {
                    if let Some(name) = made.pop() {
                        session.apply(Action::AddStructure { name })?;
                    }
                    session.apply(Action::EditField { structure: of.clone(), field, change: new })?;
                    let Some(entry) = global.map(|id| node(session, id)).transpose()? else { return Ok(()) };
                    let all = globals(session);
                    let global = all.into_iter().find(|g| g.entry == entry).ok_or("this global is gone")?;
                    let change = GlobalEdit {
                        name: global.name,
                        address: String::new(),
                        type_name: Some(of),
                        pointer: global.is_pointer,
                        kind: session.entry_change(entry).var_type,
                        note: global.note,
                    };
                    let change = global_change(change, session);
                    session.apply(Action::EditGlobal { entry: Some(entry), change })
                })?;
                return Ok(Reply::Done);
            }
            ObjectDo::RemoveField { id } => Action::RemoveField(node(session, id)?),
            ObjectDo::EditGlobal { id, change } => {
                let entry = id.map(|id| node(session, id)).transpose()?;
                let made = change.type_name.as_deref().map(str::trim).filter(|name| {
                    !name.is_empty() && *name != UNKNOWN && session.table.structures().iter().all(|s| s.1 != *name)
                });
                let made = made.map(String::from);
                let change = global_change(change, session);
                step(session, |session| {
                    if let Some(name) = made {
                        session.apply(Action::AddStructure { name })?;
                    }
                    session.apply(Action::EditGlobal { entry, change })
                })?;
                return Ok(Reply::Done);
            }
            ObjectDo::RemoveGlobal { id } => Action::RemoveGlobal(node(session, id)?),
            ObjectDo::AddPlace { way, name, kind, size } => {
                add_place(session, &way, name, &kind, size)?;
                return Ok(Reply::Done);
            }
            ObjectDo::Suggest => Action::ReadGameCode,
        };
        session.apply(action)?;
        Ok(Reply::Done)
    }

    /// Without the session's lock: it may look at thousands of objects.
    fn find_value(&self, wish: FindValue) -> Result<Vec<ValuePath>, String> {
        let (process, base) = {
            let mut session = self.session();
            (process(&session)?, session.eval(&wish.way)?)
        };
        let (kind, style) = {
            let core = convert::to_core(wish.kind.into(), wish.value.len().max(1));
            (core, Style::default())
        };
        let value = kind.parse(&wish.value, style, &[])?;
        let size = process.pointer_size();
        let paths = match wish.within {
            None => find(&*process, base, size, &value, SPAN, wish.levels.clamp(1, MOST_LEVELS)),
            Some(all) => {
                let all = all.into_iter().map(|offsets| Path { offsets });
                all.filter(|path| holds(&*process, base, size, path, &value)).collect()
            }
        };
        let row = |path: Path| ValuePath {
            text: path.text(),
            way: path.way(wish.way.trim()),
            value: find_value::follow(&*process, base, size, &path)
                .and_then(|at| process.read_vec(at, kind.size()))
                .map(|bytes| kind.format(&bytes, style)),
            offsets: path.offsets,
        };
        Ok(paths.into_iter().map(row).collect())
    }
}
