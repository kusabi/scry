//! What is told about entries, code and a stopped game.

use scry_core::address::describe;
use scry_core::code::Line;
use scry_core::moment::{Moment, explain, register_name};
use scry_core::pointer_path;
use scry_core::value::{Number, Style, ValueType};
use scry_core::watch::{Flow, Why};
use scry_session::{EntryKind, Session, named_type};
use scry_table::NodeId;
use serde_json::{Map, Value, json};

/// More of one text would fill the AI's memory.
const LONG: usize = 60_000;

pub fn cut(text: String) -> String {
    match text.char_indices().nth(LONG) {
        Some((end, _)) => format!("{} (cut off here: it is {} bytes long)", &text[..end], text.len()),
        None => text,
    }
}

pub fn hex(address: u64) -> Value {
    format!("{address:X}").into()
}

/// The address, and by its module where it has one.
pub fn place(s: &Session, address: u64) -> Value {
    describe(address, &s.modules).into()
}

/// `len` is in letters or bytes.
pub fn value_type(s: &Session, name: &str, len: usize) -> Result<ValueType, String> {
    let is = |other: &str| name.trim().eq_ignore_ascii_case(other);
    Ok(match () {
        _ if is("Pointer") => ValueType::Pointer { size: s.game().map_or(8, |p| p.pointer_size()) },
        _ if is("String") => ValueType::Text { len, wide: false, stop_at_zero: true },
        _ if is("Unicode String") => ValueType::Text { len, wide: true, stop_at_zero: true },
        _ if is("Array of byte") => ValueType::Bytes { len },
        _ => named_type(name.trim()).ok_or_else(|| {
            let numbers = Number::ALL.map(Number::name).join(", ");
            format!("there is no type '{name}'. There are {numbers}, Pointer, String, Unicode String and Array of byte")
        })?,
    })
}

fn path(s: &Session, entry: NodeId) -> String {
    let change = s.entry_change(entry);
    pointer_path::join(&change.address, &change.offsets)
}

pub fn entry(s: &mut Session, entry: NodeId, is_whole: bool) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), json!(entry));
    out.insert("name".into(), s.table.description(entry).into());
    let kind = s.kind(entry);
    let name = match &kind {
        EntryKind::Group => "Group".into(),
        EntryKind::Script => "Script".into(),
        EntryKind::Value(..) | EntryKind::Unknown(_) => s.entry_change(entry).var_type,
    };
    out.insert("type".into(), name.into());
    if matches!(kind, EntryKind::Value(..) | EntryKind::Unknown(_)) {
        out.insert("address".into(), path(s, entry).into());
        if is_whole && s.game().is_some() {
            let at = s.address(entry).map_or_else(|e| format!("nowhere now: {e}").into(), hex);
            out.insert("is_at".into(), at);
        }
        out.insert("value".into(), s.read_value(entry).map(cut).into());
    }
    if matches!(kind, EntryKind::Script | EntryKind::Value(..)) {
        out.insert("on".into(), s.is_active(entry).into());
    }
    let inside = s.table.entries(Some(entry)).len();
    if inside > 0 {
        out.insert("entries_inside".into(), inside.into());
    }
    if is_whole {
        let parent = s.table.parent_entry(entry);
        out.insert("inside".into(), json!(parent));
        if kind == EntryKind::Script {
            out.insert("script".into(), cut(s.entry_change(entry).script).into());
        }
    }
    out.into()
}

pub fn line(s: &Session, line: &Line) -> String {
    let bytes: String = line.bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
    format!("{} | {bytes} | {}", describe(line.address, &s.modules), line.text())
}

fn registers(s: &Session, moment: &Moment) -> Value {
    let is_64 = s.game().is_none_or(|p| p.is_64);
    let all = moment.registers.iter().take(if is_64 { 16 } else { 8 }).enumerate();
    all.map(|(i, value)| (register_name(i, is_64), hex(*value))).collect::<Map<_, _>>().into()
}

/// The registers, and what the instruction at `address` did with them.
pub fn moment(s: &Session, address: u64, moment: &Moment) -> Value {
    let words = s.game().and_then(|p| explain(&**p, address, p.is_64, moment)).and_then(|meaning| meaning.words);
    json!({ "registers": registers(s, moment), "does": words })
}

pub fn flow(s: &Session) -> Value {
    match s.flow() {
        Flow::Runs => json!("runs"),
        Flow::Steps => json!("runs to where a step ends"),
        Flow::Stopped(stop) => {
            let why = match stop.why {
                Why::Breakpoint => "a breakpoint".into(),
                Why::Used(Some(by)) => format!("{} used a value with a breakpoint", describe(by, &s.modules)),
                Why::Used(None) => "a value with a breakpoint was used".into(),
                Why::Step => "a step".into(),
                Why::Pause => "a pause".into(),
            };
            json!({
                "stopped_before": place(s, stop.moment.ip),
                "by": why,
                "registers": registers(s, &stop.moment),
            })
        }
    }
}

pub fn read(s: &Session, address: u64, kind: ValueType) -> Option<String> {
    s.read_at(address, kind, Style::default())
}
