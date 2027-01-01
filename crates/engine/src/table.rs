//! Requests that change or copy the table. Each is one step to undo.

use crate::files::{LARGEST, keep_scripts};
use crate::rows::{entry, whole_path};
use crate::{Engine, convert, process, scans};
use scry_core::Memory;
use scry_core::address::describe;
use scry_protocol::{
    Address, Edit, Failure, Format, GroupEdit, MOST_BYTES, MOST_OFFSETS, PathView, Place as Typed, Reply, Request,
    parse_offset, split_path,
};
use scry_session::{Action, EntryKind, Session};
use scry_table::{NodeId, Place};
use std::collections::HashSet;

/// Bytes of a new entry for text or bytes.
const TEXT_LENGTH: usize = 16;

/// What a user typed as the base of an address, as a table keeps it: by its module, in quotes. What cannot be worked
/// out here and now, and is no name of a module, is a mistake.
fn stored(session: &mut Session, typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.contains('"') {
        return session.eval(typed).map(|_| typed.into());
    }
    match typed.parse::<Typed>() {
        Ok(Typed::Address(Address(address))) => return Ok(describe(address, &session.modules)),
        Ok(Typed::Relative(_)) => return Ok(typed.into()),
        Ok(Typed::Module { name, offset }) => {
            let loaded = session.modules.iter().find(|m| m.name.eq_ignore_ascii_case(&name));
            if let Some(module) = loaded {
                return Ok(format!("\"{}\"+{offset:X}", module.name));
            }
            // A module that is not loaded now can still be kept.
            let lower = name.to_lowercase();
            if session.eval(typed).is_err() && [".exe", ".dll"].iter().any(|end| lower.ends_with(end)) {
                return Ok(format!("\"{name}\"+{offset:X}"));
            }
        }
        _ => {}
    }
    let found = session.eval(typed);
    found.map(|_| typed.into()).map_err(|e| {
        if e != format!("'{typed}' is unknown") {
            return e;
        }
        format!("\"{typed}\" is not a hexadecimal address, module+offset, module.Function or a name of this table")
    })
}

/// The same for a whole pointer path, as its base and offsets in the order they are followed.
pub(crate) fn path(session: &mut Session, typed: &str) -> Result<(String, Vec<String>), String> {
    let (base, offsets) = split_path(typed).map_err(|e| e.to_string())?;
    Ok((stored(session, &base)?, offsets.into_iter().map(scry_protocol::offset_text).collect()))
}

pub fn place(session: &Session, parent: Option<u64>, before: Option<u64>) -> Result<Place, String> {
    let parent = parent.map(|id| entry(&session.table, id)).transpose()?;
    let Some(before) = before else { return Ok(Place::Inside(parent)) };
    let before = entry(&session.table, before)?;
    if session.table.parent_entry(before) != parent {
        return Err("the place to put it is somewhere else now".into());
    }
    Ok(Place::Before(before))
}

/// Without those that are inside another of them, in the order they are shown.
fn outermost(session: &Session, ids: &[u64]) -> Result<Vec<NodeId>, String> {
    let chosen = ids.iter().map(|id| entry(&session.table, *id)).collect::<Result<HashSet<_>, _>>()?;
    let is_inside = |mut at: NodeId| {
        while let Some(parent) = session.table.parent_entry(at) {
            if chosen.contains(&parent) {
                return true;
            }
            at = parent;
        }
        false
    };
    Ok(session.table.all_entries().into_iter().filter(|e| chosen.contains(e) && !is_inside(*e)).collect())
}

fn format_now(session: &Session, entry: NodeId) -> Result<(Format, usize), String> {
    match session.kind(entry) {
        EntryKind::Value(kind, style) => {
            let binary = session.table.flag(entry, "ShowAsBinary");
            Ok((convert::format_of(kind, style, binary), kind.size()))
        }
        _ => Err("this has no value".into()),
    }
}

fn set_value(session: &mut Session, entry: NodeId, text: &str) -> Result<(), String> {
    let text = match format_now(session, entry) {
        Ok((format, _)) => convert::typed(text, format)?,
        Err(_) => text.into(),
    };
    session.apply(Action::SetValue { entry, text })
}

fn edit(session: &mut Session, entry: NodeId, edit: Edit) -> Result<(), String> {
    let mut change = session.entry_change(entry);
    match edit {
        Edit::Value(text) => return set_value(session, entry, &text),
        Edit::HideWhenOff(on) => return session.apply(Action::SetOption { entry, name: "moHideChildren", on }),
        Edit::Color(color) => {
            change.color = color.as_deref().map(color_of).transpose()?;
        }
        Edit::Hotkeys(rows) => change.hotkeys = crate::options::hotkeys(&change.hotkeys, rows)?,
        Edit::Description(text) => change.description = text,
        Edit::Address(typed) => (change.address, change.offsets) = path(session, &typed)?,
        Edit::Offsets(offsets) => {
            if offsets.len() > MOST_OFFSETS {
                return Err(format!("a path has at most {MOST_OFFSETS} offsets"));
            }
            let text = |typed: &String| match parse_offset(typed) {
                Ok(offset) => Ok(scry_protocol::offset_text(offset)),
                // Anything else that a table can have there, such as a name.
                Err(e) => session.eval(typed).map(|_| typed.clone()).map_err(|_| e.to_string()),
            };
            change.offsets = offsets.iter().map(text).collect::<Result<_, _>>()?;
        }
        Edit::Kind(kind) => {
            let (now, length) = format_now(session, entry)?;
            let is_long = |kind| matches!(kind, scry_protocol::ValueType::Text | scry_protocol::ValueType::Bytes);
            let length = if is_long(now.kind) { length } else { TEXT_LENGTH };
            // What only fits the old type does not stay.
            let keeps = now.notation != scry_protocol::Notation::Binary;
            let mut format = Format { kind, ..now };
            if !keeps || matches!(now.kind, scry_protocol::ValueType::Bits { .. }) {
                format.notation = scry_protocol::Notation::Signed;
            }
            convert::set_format(&mut change, format, length);
        }
        Edit::Notation(notation) => {
            let (now, length) = format_now(session, entry)?;
            convert::set_format(&mut change, Format { notation, ..now }, length);
        }
        Edit::Style(style) => {
            let (now, length) = format_now(session, entry)?;
            convert::set_format(&mut change, Format { style, ..now }, length);
        }
        Edit::Length(length) => {
            if !(1..=MOST_BYTES).contains(&length) {
                return Err(format!("from 1 to {MOST_BYTES} bytes"));
            }
            let (now, _) = format_now(session, entry)?;
            convert::set_format(&mut change, now, length);
        }
    }
    session.apply(Action::EditEntry { entry, change: Box::new(change) })
}

fn color_of(text: &str) -> Result<[u8; 3], String> {
    let number = u32::from_str_radix(text, 16).ok().filter(|_| text.len() == 6);
    let number = number.ok_or_else(|| format!("\"{text}\" is not a colour"))?;
    Ok([(number >> 16) as u8, (number >> 8) as u8, number as u8])
}

/// The colour and description can be those of a group or script too.
fn edit_any(session: &mut Session, id: u64, change: Edit) -> Result<(), String> {
    let entry = entry(&session.table, id)?;
    edit(session, entry, change)
}

/// Makes the change, and finds the entry it added.
pub fn added(session: &mut Session, action: Action) -> Result<NodeId, String> {
    let known: HashSet<NodeId> = session.table.all_entries().into_iter().collect();
    session.apply(action)?;
    let new = session.table.all_entries().into_iter().find(|e| !known.contains(e));
    new.ok_or_else(|| "nothing was added".into())
}

/// As one step to undo, also what was done before something failed.
pub fn step<T>(session: &mut Session, work: impl FnOnce(&mut Session) -> Result<T, String>) -> Result<T, String> {
    let before = session.table.revision();
    let done = work(session);
    session.table.join_since(before);
    done
}

impl Engine {
    pub(crate) fn table_request(&self, request: Request) -> Result<Reply, String> {
        let mut own = self.own();
        let mut session = self.session();
        let session = &mut *session;
        use Request as R;
        match request {
            R::AddAddresses { addresses, kind } => {
                own.add_entries(session, addresses, kind.into(), TEXT_LENGTH)?;
            }
            R::AddRange { address, kind, length } => {
                own.add_entries(session, vec![address], kind.into(), length.min(MOST_BYTES))?;
            }
            R::AddAddress { address, kind } => {
                process(session)?;
                let (base, offsets) = path(session, &address)?;
                step(session, |session| {
                    let entry = scans::add(session, &base, &offsets, Place::Inside(None))?;
                    let mut change = session.entry_change(entry);
                    convert::set_format(&mut change, kind.into(), TEXT_LENGTH);
                    session.apply(Action::EditEntry { entry, change: Box::new(change) })
                })?;
            }
            R::FollowPath { id, base, offsets, kind, notation, style, length } => {
                let entry = id.map(|id| entry(&session.table, id)).transpose()?;
                let (base, mut all) = split_path(&base).map_err(|e| e.to_string())?;
                for offset in offsets {
                    all.push(parse_offset(&offset).map_err(|e| e.to_string())?);
                }
                if all.len() > MOST_OFFSETS {
                    return Err(format!("a path has at most {MOST_OFFSETS} offsets"));
                }
                let offsets: Vec<String> = all.into_iter().map(scry_protocol::offset_text).collect();
                let kept = stored(session, &base)?;
                let steps = session.steps(entry, &kept, &offsets).unwrap_or_default();
                let format = Format { kind, notation, style };
                let core = convert::to_core(format, length.min(MOST_BYTES));
                let end = steps.get(offsets.len()).copied();
                let bytes = end.and_then(|at| session.process.as_ref()?.read_vec(at, core.size()));
                let place = crate::rows::without_quotes(&kept);
                return Ok(Reply::FollowPath(PathView {
                    path: whole_path(&place, &offsets),
                    base,
                    offsets,
                    steps: steps.into_iter().map(Address).collect(),
                    value: bytes.map(|b| convert::show(&b, core, format)),
                }));
            }
            R::EditEntry { id, edit } => step(session, |session| edit_any(session, id, edit))?,
            R::EditEntries { ids, edits } => step(session, |session| {
                for id in ids {
                    for edit in &edits {
                        edit_any(session, id, edit.clone())?;
                    }
                }
                Ok(())
            })?,
            R::SetValues { ids, value } => {
                let mut failures = Vec::new();
                for id in ids {
                    let done = entry(&session.table, id).and_then(|entry| {
                        let is_group = !matches!(session.kind(entry), EntryKind::Value(..));
                        if is_group && !session.table.option(entry, "moRecursiveSetValue") {
                            return Err("this group does not pass values on to its entries".into());
                        }
                        set_value(session, entry, &value)
                    });
                    failures.extend(done.err().map(|reason| Failure { id, reason: crate::sentence(reason) }));
                }
                return Ok(Reply::SetValues(failures));
            }
            R::SetFrozen { id, frozen } => {
                let entry = entry(&session.table, id)?;
                session.apply(Action::Freeze { entry, on: frozen })?;
            }
            R::RemoveEntries { ids } => {
                let action = Action::RemoveEntries(outermost(session, &ids)?);
                keep_scripts(session, &action)?;
                session.apply(action)?;
            }
            R::AddGroup { parent, before, ids } => {
                let place = place(session, parent, before)?;
                let moved = outermost(session, &ids)?;
                let group = step(session, |session| {
                    let group = added(session, Action::AddGroup { description: "New group".into(), place })?;
                    for entry in moved {
                        session.apply(Action::MoveEntry { entry, place: Place::Inside(Some(group)) })?;
                    }
                    Ok(group)
                })?;
                return Ok(Reply::AddGroup(u64::from(group.number())));
            }
            R::MoveEntries { ids, parent, before } => {
                let place = place(session, parent, before)?;
                let moved = outermost(session, &ids)?;
                if let Place::Before(before) = place
                    && moved.contains(&before)
                {
                    return Ok(Reply::Done);
                }
                let target = match place {
                    Place::Inside(target) => target,
                    Place::Before(target) | Place::After(target) => Some(target),
                };
                if target.is_some_and(|t| moved.iter().any(|m| session.table.doc().is_inside(t, *m))) {
                    return Err("an entry cannot go inside itself".into());
                }
                step(session, |session| {
                    moved.into_iter().try_for_each(|entry| session.apply(Action::MoveEntry { entry, place }))
                })?;
            }
            R::EditGroup { id, edit } => {
                let entry = entry(&session.table, id)?;
                let mut option = |name, on| session.apply(Action::SetOption { entry, name, on });
                match edit {
                    GroupEdit::Description(text) => session.apply(Action::SetDescription { entry, text })?,
                    GroupEdit::HideWhenOff(on) => option("moHideChildren", on)?,
                    GroupEdit::PassesValues(on) => option("moRecursiveSetValue", on)?,
                    GroupEdit::TogglesEntries(on) => step(session, |session| {
                        ["moActivateChildrenAsWell", "moDeactivateChildrenAsWell"]
                            .into_iter()
                            .try_for_each(|name| session.apply(Action::SetOption { entry, name, on }))
                    })?,
                }
            }
            R::UndoTable | R::RedoTable => {
                let is_undo = matches!(request, R::UndoTable);
                let (can, action) = if is_undo {
                    (session.table.can_undo(), Action::Undo)
                } else {
                    (session.table.can_redo(), Action::Redo)
                };
                if !can {
                    return Err(format!("there is nothing to {}", if is_undo { "undo" } else { "redo" }));
                }
                keep_scripts(session, &action)?;
                session.apply(action)?;
            }
            R::CopyEntries { ids } => {
                let chosen = outermost(session, &ids)?;
                if chosen.is_empty() {
                    return Err("choose what to copy".into());
                }
                return Ok(Reply::CopyEntries(session.copy(&chosen)));
            }
            R::PasteEntries { text, parent, before } => {
                if text.len() as u64 > LARGEST {
                    return Err("that is too large to be entries of a table".into());
                }
                let place = place(session, parent, before)?;
                let known: HashSet<NodeId> = session.table.all_entries().into_iter().collect();
                session.apply(Action::Paste { xml: text, place })?;
                let new: HashSet<NodeId> =
                    session.table.all_entries().into_iter().filter(|e| !known.contains(e)).collect();
                if new.is_empty() {
                    let _ = session.apply(Action::Undo);
                    return Err("there are no entries in it".into());
                }
                let is_top = |e: &&NodeId| session.table.parent_entry(**e).is_none_or(|p| !new.contains(&p));
                let mut top: Vec<u64> = new.iter().filter(is_top).map(|e| u64::from(e.number())).collect();
                top.sort_unstable();
                return Ok(Reply::PasteEntries(top));
            }
            _ => return Err("that is not about the table".into()),
        }
        Ok(Reply::Done)
    }
}
