//! The table's entries as Lua sees them: `memrec` and the address list.
//!
//! Lua works on a copy of the table and never on the table itself. What it changes is kept as [`RecordEdit`]s, which
//! the session does to the real one with `Action::EditRecords`: before another entry is turned on or off, and once
//! all blocks have returned. New entries get the same `NodeId` in both, as long as nobody else changed the table.
//!
//! Turning an entry on or off is up to the session, and happens at once as tables expect: Lua waits
//! (`lua/turns.rs`). All that changes something needs the user's yes, just as writing to the game does.

use crate::OPTIONS;
use crate::entry::kind_in;
use crate::lua::table_script::{World, lacks};
use crate::lua::turns::wish;
use crate::lua::write::change;
use crate::{EntryKind, Session, set_length};
use mlua::{AnyUserData, IntoLua, Lua, MetaMethod, MultiValue, UserData, UserDataMethods, Value};
use scry_table::{Edit, NodeId, Place, Table};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What changes entries, as the question to the user names it.
const SETS: [&str; 18] = [
    ".Active",
    ".Value",
    ".Address",
    ".Description",
    ".Script",
    ".Type",
    ".Color",
    ".Options",
    ".Parent",
    ".IsGroupHeader",
    ".ShowAsHex",
    ".ShowAsSigned",
    ".Text",
    ".DisplayAsDropDownListItem",
    ".DropDownDescriptionOnly",
    ".DropDownReadOnly",
    ".Startbit",
    ".Size",
];
const CALLS: [&str; 10] = [
    "setActive",
    "setValue",
    "setAddress",
    "setDescription",
    "setScript",
    "setType",
    "appendToEntry",
    "delete",
    "createMemoryRecord",
    "memoryrecord_unfreeze",
];

/// What the original's entries have and ours do not.
const NOT_YET: &str = " AddressString AllowDecrease AllowIncrease Async AsyncProcessing AsyncProcessingTime Collapsed \
    CustomType DisplayValue DontSave DropDownLinked DropDownLinkedMemrec HasMouseOver Hotkey HotkeyCount \
    IsAddressGroupHeader IsReadable IsReadableAddress NumericalValue Offset OffsetCount OffsetText \
    OnActivate OnActivationFailure OnDeactivate OnDestroy OnGetDisplayValue OnValueChanged OnValueChangedByUser \
    ScriptHotKey Selected VarType beginEdit createHotkey disableWithoutExecute endEdit getHotkey getHotkeyByID \
    getHotkeyCount getOffset getOffsetCount isSelected setOffset setOffsetCount setColor \
    List LoadedTableVersion SelCount SelectedRecord disableAllWithoutExecute doAddressChange doDescriptionChange \
    doTypeChange doValueChange getMemoryRecordsWithDescription getSelectedRecord getSelectedRecords \
    setSelectedRecord ";

/// The original's names and numbers. `String` with two bytes per letter has a number of its own for changing it.
const TYPES: [(&str, i64); 12] = [
    ("Byte", 0),
    ("2 Bytes", 1),
    ("4 Bytes", 2),
    ("8 Bytes", 3),
    ("Float", 4),
    ("Double", 5),
    ("String", 6),
    ("Array of byte", 8),
    ("Binary", 9),
    (SCRIPT, 11),
    ("Custom", 13),
    ("Grouped", 14),
];
const WIDE: i64 = 7;
const POINTER: i64 = 12;
const SCRIPT: &str = "Auto Assembler Script";
/// Where the original leaves the colour to Windows.
const NO_COLOR: i64 = 0x8000_0008u32 as i32 as i64;

/// More than any script needs. Lua's own limit on memory does not count what we keep.
const MOST_EDITS: usize = 100_000;
const MOST_TEXT: usize = 256 << 20;

/// One change of the table by Lua.
#[derive(Clone, Debug)]
pub enum RecordEdit {
    /// As the original makes one: 4 bytes at address 0, last of all.
    Add,
    Remove(NodeId),
    /// Last inside another entry, or last of all.
    Move(NodeId, Option<NodeId>),
    Description(NodeId, String),
    /// The offsets in the order of the file.
    Address(NodeId, String, Vec<String>),
    Type {
        entry: NodeId,
        var_type: &'static str,
        wide: bool,
        hex: bool,
    },
    Group(NodeId, bool),
    Color(NodeId, Option<[u8; 3]>),
    /// Any plain value, by its name in the file.
    Set(NodeId, &'static str, Option<String>),
    Flag {
        entry: NodeId,
        part: &'static str,
        name: &'static str,
        on: bool,
    },
}

impl RecordEdit {
    /// The same on the copy and on the table. Returns the new entry.
    fn apply(&self, e: &mut Edit) -> Option<NodeId> {
        match self {
            RecordEdit::Add => {
                let entry = e.add_entry(Place::Inside(None), "Plugin Address");
                e.set(entry, "VariableType", Some("4 Bytes"));
                e.set(entry, "Address", Some("0"));
                return Some(entry);
            }
            RecordEdit::Remove(entry) => e.remove_entry(*entry),
            RecordEdit::Move(entry, parent) => _ = e.move_entry(*entry, Place::Inside(*parent)),
            RecordEdit::Description(entry, text) => e.set_description(*entry, text),
            RecordEdit::Address(entry, address, offsets) => {
                e.set(*entry, "Address", Some(address));
                e.set_offsets(*entry, offsets);
            }
            RecordEdit::Type { entry, var_type, wide, hex } => {
                e.set(*entry, "VariableType", Some(var_type));
                e.set(*entry, "CustomType", None);
                set_length(e, *entry, var_type, None);
                if *wide {
                    e.set(*entry, "Unicode", Some("1"));
                }
                if *hex {
                    e.set_flag(*entry, "ShowAsHex", true);
                }
                if *var_type == SCRIPT {
                    e.set(*entry, "Address", None);
                    e.set_offsets(*entry, &[]);
                } else {
                    e.set(*entry, "AssemblerScript", None);
                }
            }
            RecordEdit::Group(entry, on) => {
                for (name, value) in [("VariableType", "4 Bytes"), ("Address", "0")] {
                    e.set(*entry, name, (!on).then_some(value));
                }
                e.set_offsets(*entry, &[]);
                e.set_flag(*entry, "GroupHeader", *on);
            }
            RecordEdit::Color(entry, rgb) => e.set_color(*entry, *rgb),
            RecordEdit::Set(entry, name, value) => e.set(*entry, name, value.as_deref()),
            RecordEdit::Flag { entry, part: "Options", name, on } => e.set_option(*entry, name, *on),
            RecordEdit::Flag { entry, part, name, on } => e.set_part_flag(*entry, part, name, *on),
        }
        None
    }

    fn size(&self) -> usize {
        let more = match self {
            RecordEdit::Description(_, text) | RecordEdit::Set(_, _, Some(text)) => text.len(),
            RecordEdit::Address(_, text, offsets) => text.len() + offsets.iter().map(String::len).sum::<usize>(),
            _ => 0,
        };
        more + 64
    }
}

/// The order of the entries, and the ways to find one.
struct Known {
    all: Vec<NodeId>,
    index: HashMap<NodeId, usize>,
    ids: HashMap<i64, NodeId>,
    /// In lower case. Of several, the original takes the last.
    names: HashMap<String, NodeId>,
}

type Choices = Arc<Vec<(String, String)>>;

/// The table as the Lua that runs now sees it, and what it did to that.
pub(crate) struct Records {
    table: Table,
    /// The revision of the real table that this is a copy of.
    pub base: u64,
    pub active: HashSet<NodeId>,
    /// Those that are being turned on or off, this script's own among them.
    pub busy: HashSet<NodeId>,
    pub edits: Vec<RecordEdit>,
    size: usize,
    /// New bytes for values that are held.
    pub held: Vec<(NodeId, Vec<u8>)>,
    known: Option<Known>,
    choices: HashMap<NodeId, Choices>,
    sources: Option<HashMap<String, NodeId>>,
    /// The table's comments and headers by address, once they are asked for.
    notes: Option<HashMap<u64, (String, String)>>,
}

impl Records {
    pub fn is_changed(&self) -> bool {
        !self.edits.is_empty() || !self.held.is_empty()
    }

    fn there(&self, entry: NodeId) -> Result<(), String> {
        match self.table.doc().attached(entry) {
            true => Ok(()),
            false => Err("this entry is no longer in the table".into()),
        }
    }

    fn known(&mut self) -> &Known {
        let table = &self.table;
        self.known.get_or_insert_with(|| {
            let all = table.all_entries();
            let index = all.iter().enumerate().map(|(i, e)| (*e, i)).collect();
            // Of several with the same ID the first.
            let ids = all.iter().rev().filter_map(|e| Some((table.id(*e)?, *e))).collect();
            let names = all.iter().map(|e| (table.description(*e).to_lowercase(), *e)).collect();
            Known { all, index, ids, names }
        })
    }

    fn choices(&mut self, entry: NodeId) -> Choices {
        if let Some(choices) = self.choices.get(&entry) {
            return choices.clone();
        }
        let table = &self.table;
        let sources = self.sources.get_or_insert_with(|| table.drop_down_sources());
        let all = table.drop_down(entry, sources).map(|d| d.choices).unwrap_or_default();
        let all = Arc::new(all.into_iter().map(|c| (c.value, c.label)).collect());
        self.choices.insert(entry, Arc::clone(&all));
        all
    }

    fn edit(&mut self, edit: RecordEdit) -> Result<Option<NodeId>, String> {
        // A timer says the same again and again, which would count as a change of the table each time.
        let is_same = match &edit {
            RecordEdit::Description(entry, text) => self.table.description(*entry) == *text,
            RecordEdit::Color(entry, rgb) => self.table.color(*entry) == *rgb,
            RecordEdit::Set(entry, name, value) => self.table.value(*entry, name) == *value,
            _ => false,
        };
        if is_same {
            return Ok(None);
        }
        self.size += edit.size();
        if self.edits.len() >= MOST_EDITS || self.size > MOST_TEXT {
            return Err("this Lua changes too much of the table".into());
        }
        // Not for each of a thousand new addresses.
        let moves = match edit {
            RecordEdit::Add | RecordEdit::Remove(_) | RecordEdit::Move(..) | RecordEdit::Description(..) => true,
            RecordEdit::Set(_, name, _) => name == "DropDownList",
            _ => false,
        };
        if moves {
            self.known = None;
            self.choices.clear();
            self.sources = None;
        }
        let new = self.table.edit(|e| edit.apply(e));
        self.edits.push(edit);
        Ok(new)
    }

    /// What cannot be turned off any more once its entry is gone, or no script any more.
    fn is_in_use(&self, entry: NodeId) -> bool {
        self.busy.contains(&entry) || self.active.contains(&entry) && kind_in(&self.table, entry) == EntryKind::Script
    }
}

impl Session {
    pub(crate) fn records(&self) -> Records {
        let mut table = self.table.copy();
        // One copy of it is enough.
        table.begin_step();
        Records {
            table,
            base: self.table.revision(),
            active: self.active_entries(),
            busy: self.busy_entries(),
            edits: Vec::new(),
            size: 0,
            held: Vec::new(),
            known: None,
            choices: HashMap::new(),
            sources: None,
            notes: None,
        }
    }

    pub(crate) fn active_entries(&self) -> HashSet<NodeId> {
        let held = self.frozen.keys().chain(&self.active_groups).copied();
        held.chain(self.scripts.iter().map(|on| on.entry)).collect()
    }

    pub(crate) fn busy_entries(&self) -> HashSet<NodeId> {
        self.turns.iter().filter_map(|t| t.entries.front()).copied().collect()
    }

    /// What Lua did to the table, as one step to undo.
    pub(crate) fn edit_records(&mut self, edits: &[RecordEdit]) -> Result<(), String> {
        let doc = self.table.doc();
        for on in &self.scripts {
            let is_lost = edits.iter().any(|edit| match edit {
                RecordEdit::Remove(entry) => doc.is_inside(on.entry, *entry),
                RecordEdit::Type { entry, .. } | RecordEdit::Group(entry, _) => *entry == on.entry,
                _ => false,
            });
            if is_lost && doc.attached(on.entry) {
                return Err(format!(
                    "{} is on, and could not be turned off any more",
                    self.table.description(on.entry)
                ));
            }
        }
        for edit in edits {
            if let RecordEdit::Address(entry, ..) | RecordEdit::Type { entry, .. } | RecordEdit::Group(entry, _) = edit
            {
                self.frozen.remove(entry);
            }
        }
        self.table.edit(|e| edits.iter().for_each(|edit| _ = edit.apply(e)));
        self.drop_missing();
        Ok(())
    }
}

impl World {
    /// The comment or header at a place: what Lua said last, or else what the table has.
    pub(crate) fn note(&mut self, at: u64, is_header: bool) -> String {
        if let Some(text) = self.said(at, is_header) {
            return text;
        }
        let Some(records) = &self.records else { return String::new() };
        if records.notes.is_none() {
            let all = records.table.comments();
            let place = |c: scry_table::Comment| Some((self.eval(&c.address)?, (c.comment, c.header)));
            let notes = all.into_iter().filter_map(place).collect();
            if let Some(records) = &mut self.records {
                records.notes = Some(notes);
            }
        }
        let notes = self.records.as_ref().and_then(|r| r.notes.as_ref()?.get(&at));
        notes.map(|(comment, header)| if is_header { header } else { comment }.clone()).unwrap_or_default()
    }

    /// Nothing that changes an entry, or turns one on or off, gets past this.
    fn may_change(&mut self, name: &str) -> Result<(), String> {
        if self.block.is_none() {
            return Err(format!("entries cannot be changed here: {name}"));
        }
        self.may_write(name)
    }

    fn address_of(&self, entry: NodeId) -> Option<u64> {
        let table = &self.records.as_ref()?.table;
        let text = table.value(entry, "Address")?;
        let mut base = self.eval(text.trim())?;
        if text.trim().starts_with(['+', '-']) {
            base = base.wrapping_add(self.address_of(table.parent_entry(entry)?)?);
        }
        let offsets = table.offsets(entry);
        self.with_context(|c| c.follow(c.wrap(base), &offsets).ok()).flatten()
    }
}

fn records(world: &mut World) -> Result<&mut Records, String> {
    world.records.as_mut().ok_or_else(|| "the table is not there".into())
}

/// The entry has to be there still.
fn on_entry<R>(lua: &Lua, entry: NodeId, work: impl FnOnce(&mut Records) -> Result<R, String>) -> mlua::Result<R> {
    change(lua, |w| {
        let records = records(w)?;
        records.there(entry)?;
        work(records)
    })
}

/// As the original turns a value into text.
pub(crate) fn text(lua: &Lua, value: Value) -> mlua::Result<String> {
    let kind = value.type_name();
    let text = lua.coerce_string(value)?;
    let text = text.ok_or_else(|| mlua::Error::runtime(format!("a text is needed, not {kind}")))?;
    Ok(text.to_string_lossy())
}

pub(crate) fn whole(lua: &Lua, value: Value) -> mlua::Result<i64> {
    let kind = value.type_name();
    lua.coerce_integer(value)?.ok_or_else(|| mlua::Error::runtime(format!("a whole number is needed, not {kind}")))
}

pub(crate) fn is_true(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::Boolean(false))
}

/// Fails the whole script by name when the original has this. Else there is nothing by that name.
fn unknown<R>(lua: &Lua, name: &str) -> mlua::Result<Option<R>> {
    let known = NOT_YET.split_whitespace().find(|known| known.eq_ignore_ascii_case(name));
    let Some(known) = known else { return Ok(None) };
    refuse(lua, format!("{known} of table entries"))
}

pub(crate) fn refuse<R>(lua: &Lua, name: String) -> mlua::Result<R> {
    change(lua, |w| {
        if let Some(block) = w.cheat() {
            block.denied.get_or_insert(name.clone());
        }
        Err(lacks(&name))
    })
}

/// What Lua holds for an entry. It stays the same one wherever that is moved.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Record(pub NodeId);

/// `getAddressList()`.
pub(crate) struct List;

/// What is behind a name of an entry that has more behind it.
#[derive(Clone, Copy)]
enum Part {
    Child,
    Choice,
    Label,
    DropDownList,
    Binary,
    Text,
    Bytes,
    /// Of the list.
    All,
}

struct PartOf(Option<NodeId>, Part);

impl UserData for Record {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, this, key: Value| get(lua, this.0, key));
        methods.add_meta_method(MetaMethod::NewIndex, |lua, this, (key, value): (Value, Value)| {
            set(lua, this.0, &text(lua, key)?, value)
        });
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<Record>().is_ok_and(|other| *other == *this))
        });
    }
}

impl UserData for List {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, _, key: Value| get_of_list(lua, key));
        methods.add_meta_method(MetaMethod::NewIndex, |lua, _, (key, _): (Value, Value)| -> mlua::Result<()> {
            refuse(lua, format!("{} of the address list", text(lua, key)?))
        });
        methods.add_meta_method(MetaMethod::Eq, |_, _, other: AnyUserData| Ok(other.is::<List>()));
    }
}

impl UserData for PartOf {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, this, key: Value| get_part(lua, this, key));
        methods.add_meta_method(MetaMethod::NewIndex, |lua, this, (key, value): (Value, Value)| {
            set_part(lua, this, &text(lua, key)?, value)
        });
    }
}

fn record(lua: &Lua, entry: Option<NodeId>) -> mlua::Result<Value> {
    entry.map_or(Ok(Value::Nil), |entry| lua.create_userdata(Record(entry))?.into_lua(lua))
}

/// Called with a dot or a colon, as tables do both.
pub(crate) fn method<S: 'static>(
    lua: &Lua,
    run: impl Fn(&Lua, MultiValue) -> mlua::Result<MultiValue> + Send + 'static,
) -> mlua::Result<Value> {
    let call = move |lua: &Lua, mut args: MultiValue| {
        if args.len() > 1 && matches!(args.front(), Some(Value::UserData(first)) if first.is::<S>()) {
            args.pop_front();
        }
        run(lua, args)
    };
    lua.create_function(call)?.into_lua(lua)
}

fn one(value: impl IntoLua, lua: &Lua) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![value.into_lua(lua)?]))
}

fn part(lua: &Lua, entry: Option<NodeId>, part: Part) -> mlua::Result<Value> {
    lua.create_userdata(PartOf(entry, part))?.into_lua(lua)
}

fn get_of_list(lua: &Lua, key: Value) -> mlua::Result<Value> {
    if matches!(key, Value::Integer(_) | Value::Number(_)) {
        return at_index(lua, key);
    }
    let name = text(lua, key)?;
    match &*name.to_lowercase() {
        "count" => change(lua, |w| Ok(records(w)?.known().all.len()))?.into_lua(lua),
        "memoryrecord" => part(lua, None, Part::All),
        "getcount" => method::<List>(lua, |lua, _| one(get_of_list(lua, "Count".into_lua(lua)?)?, lua)),
        "getmemoryrecord" => method::<List>(lua, |lua, args| {
            let which = args.back().cloned().unwrap_or(Value::Nil);
            let is_index = lua.coerce_integer(which.clone())?.is_some();
            one(if is_index { at_index(lua, which)? } else { by_name(lua, &text(lua, which)?)? }, lua)
        }),
        "getmemoryrecordbydescription" => method::<List>(lua, |lua, args| {
            one(by_name(lua, &text(lua, args.front().cloned().unwrap_or(Value::Nil))?)?, lua)
        }),
        "getmemoryrecordbyid" => method::<List>(lua, |lua, args| {
            let id = lua.coerce_integer(args.back().cloned().unwrap_or(Value::Nil))?.unwrap_or(0);
            let found = change(lua, |w| Ok(records(w)?.known().ids.get(&id).copied()))?;
            one(record(lua, found)?, lua)
        }),
        "creatememoryrecord" => method::<List>(lua, |lua, _| {
            let new = change(lua, |w| {
                w.may_change("createMemoryRecord")?;
                records(w)?.edit(RecordEdit::Add)
            })?;
            one(record(lua, new)?, lua)
        }),
        "rebuilddescriptioncache" => method::<List>(lua, |_, _| Ok(MultiValue::new())),
        _ => match by_name(lua, &name)? {
            Value::Nil => unknown(lua, &name).map(|none| none.unwrap_or(Value::Nil)),
            found => Ok(found),
        },
    }
}

fn at_index(lua: &Lua, index: Value) -> mlua::Result<Value> {
    let index = whole(lua, index)?;
    let found = change(lua, |w| {
        let known = records(w)?.known();
        Ok(usize::try_from(index).ok().and_then(|i| known.all.get(i).copied()))
    })?;
    record(lua, found)
}

fn by_name(lua: &Lua, name: &str) -> mlua::Result<Value> {
    let found = change(lua, |w| Ok(records(w)?.known().names.get(&name.to_lowercase()).copied()))?;
    record(lua, found)
}

fn get(lua: &Lua, entry: NodeId, key: Value) -> mlua::Result<Value> {
    if matches!(key, Value::Integer(_) | Value::Number(_)) {
        return get_part(lua, &PartOf(Some(entry), Part::Child), key);
    }
    let name = text(lua, key)?;
    // For all that follows.
    on_entry(lua, entry, |_| Ok(()))?;
    let value = |of: &'static str| on_entry(lua, entry, |r| Ok(r.table.value(entry, of).unwrap_or_default()));
    let flag = |of: &'static str| on_entry(lua, entry, |r| Ok(r.table.flag(entry, of)));
    let choice_flag = |of: &'static str| {
        on_entry(lua, entry, |r| {
            let list = r.table.doc().child(entry, "DropDownList");
            Ok(list.and_then(|list| r.table.doc().attr(list, of)).is_some_and(|v| v == "1"))
        })
    };
    // The same by another name.
    let again = |name: &'static str| {
        method::<Record>(lua, move |lua, _| {
            let key = name.into_lua(lua)?;
            one(get(lua, entry, key)?, lua)
        })
    };
    let set_to = |name: &'static str| {
        method::<Record>(lua, move |lua, args| {
            set(lua, entry, name, args.back().cloned().unwrap_or(Value::Nil))?;
            Ok(MultiValue::new())
        })
    };
    match &*name.to_lowercase() {
        "description" => on_entry(lua, entry, |r| Ok(r.table.description(entry)))?.into_lua(lua),
        "id" => on_entry(lua, entry, |r| Ok(r.table.id(entry).unwrap_or(0)))?.into_lua(lua),
        "index" => on_entry(lua, entry, |r| Ok(r.known().index.get(&entry).copied()))?.into_lua(lua),
        "active" => on_entry(lua, entry, |r| Ok(r.active.contains(&entry)))?.into_lua(lua),
        "value" => get_value(lua, entry),
        "address" => value("Address")?.into_lua(lua),
        "currentaddress" => change(lua, |w| Ok(w.address_of(entry).unwrap_or(0) as i64))?.into_lua(lua),
        "type" => {
            let name = value("VariableType")?;
            TYPES.iter().find(|t| t.0 == name).map_or(0, |t| t.1).into_lua(lua)
        }
        "script" => match on_entry(lua, entry, |r| Ok(kind_in(&r.table, entry)))? {
            EntryKind::Script => value("AssemblerScript")?.into_lua(lua),
            _ => Ok(Value::Nil),
        },
        "customtypename" => value("CustomType")?.into_lua(lua),
        "color" => {
            let color = i64::from_str_radix(value("Color")?.trim(), 16);
            color.unwrap_or(NO_COLOR).into_lua(lua)
        }
        "showashex" => flag("ShowAsHex")?.into_lua(lua),
        "showassigned" => (value("ShowAsSigned")?.trim() != "0").into_lua(lua),
        "isgroupheader" => flag("GroupHeader")?.into_lua(lua),
        "options" => {
            let on = on_entry(lua, entry, |r| {
                Ok(OPTIONS.into_iter().filter(|name| r.table.option(entry, name)).collect::<Vec<_>>())
            })?;
            format!("[{}]", on.join(",")).into_lua(lua)
        }
        "count" => on_entry(lua, entry, |r| Ok(r.table.entries(Some(entry)).len()))?.into_lua(lua),
        "parent" => {
            let parent = on_entry(lua, entry, |r| Ok(r.table.parent_entry(entry)))?;
            record(lua, parent)
        }
        "child" => part(lua, Some(entry), Part::Child),
        "dropdowncount" => on_entry(lua, entry, |r| Ok(r.choices(entry).len()))?.into_lua(lua),
        "dropdownvalue" => part(lua, Some(entry), Part::Choice),
        "dropdowndescription" => part(lua, Some(entry), Part::Label),
        "dropdownlist" => part(lua, Some(entry), Part::DropDownList),
        "dropdowndescriptiononly" => choice_flag("DescriptionOnly")?.into_lua(lua),
        "dropdownreadonly" => choice_flag("ReadOnly")?.into_lua(lua),
        "displayasdropdownlistitem" => choice_flag("DisplayValueAsItem")?.into_lua(lua),
        "binary" => part(lua, Some(entry), Part::Binary),
        "string" => part(lua, Some(entry), Part::Text),
        "aob" => part(lua, Some(entry), Part::Bytes),

        "getdescription" => again("Description"),
        "getcurrentaddress" => again("CurrentAddress"),
        "gettype" => again("Type"),
        "getvalue" => again("Value"),
        "getscript" => again("Script"),
        "getactive" => again("Active"),
        "getid" => again("ID"),
        // Its offsets as well, when it has any.
        "getaddress" => method::<Record>(lua, move |lua, _| {
            let (address, offsets) = on_entry(lua, entry, |r| {
                Ok((r.table.value(entry, "Address").unwrap_or_default(), r.table.offsets(entry)))
            })?;
            let mut out = vec![address.into_lua(lua)?];
            if !offsets.is_empty() {
                let number = |text: String| change(lua, |w| Ok(w.eval(&text).unwrap_or(0) as i64));
                out.push(offsets.into_iter().map(number).collect::<mlua::Result<Vec<_>>>()?.into_lua(lua)?);
            }
            Ok(MultiValue::from_vec(out))
        }),
        "getchild" => method::<Record>(lua, move |lua, args| {
            one(get(lua, entry, whole(lua, args.back().cloned().unwrap_or(Value::Nil))?.into_lua(lua)?)?, lua)
        }),
        "setdescription" => set_to("Description"),
        "settype" => set_to("Type"),
        "setvalue" => set_to("Value"),
        "setscript" => set_to("Script"),
        "setactive" => set_to("Active"),
        "setaddress" => method::<Record>(lua, move |lua, mut args| {
            set_address(lua, entry, args.pop_front().unwrap_or(Value::Nil), args.pop_front())?;
            Ok(MultiValue::new())
        }),
        "appendtoentry" => set_to("Parent"),
        "delete" | "destroy" => method::<Record>(lua, move |lua, _| {
            delete(lua, entry)?;
            Ok(MultiValue::new())
        }),
        // Addresses are worked out each time here.
        "reinterpret" => method::<Record>(lua, |_, _| Ok(MultiValue::new())),
        _ => unknown(lua, &name).map(|none| none.unwrap_or(Value::Nil)),
    }
}

fn get_value(lua: &Lua, entry: NodeId) -> mlua::Result<Value> {
    let (kind, at) = change(lua, |w| Ok((kind_in(&records(w)?.table, entry), w.address_of(entry))))?;
    let shown = match kind {
        EntryKind::Group | EntryKind::Script => String::new(),
        EntryKind::Value(kind, style) => change(lua, |w| {
            let bytes = at.and_then(|at| w.read(&Value::Integer(at as i64), kind.size()));
            Ok(bytes.map_or("??".into(), |bytes| kind.format(&bytes, style)))
        })?,
        // One that the table's script made up.
        EntryKind::Unknown(name) => {
            let customs: mlua::Table = lua.named_registry_value("customs")?;
            let Some(custom) = customs.raw_get::<Option<mlua::Table>>(&*name)? else {
                return refuse(lua, format!("the type {name}"));
            };
            let size = custom.raw_get::<usize>("size")?;
            let Some(at) = at.map(|at| Value::Integer(at as i64)) else { return "??".into_lua(lua) };
            let Some(bytes) = change(lua, |w| Ok(w.read(&at, size)))? else { return "??".into_lua(lua) };
            let mut given: MultiValue = bytes.into_iter().map(|b| Value::Integer(b as i64)).collect();
            given.push_back(at);
            text(lua, custom.raw_get::<mlua::Function>("show")?.call(given)?)?
        }
    };
    shown.into_lua(lua)
}

fn set(lua: &Lua, entry: NodeId, name: &str, value: Value) -> mlua::Result<()> {
    let is = name.to_lowercase();
    on_entry(lua, entry, |_| Ok(()))?;
    if matches!(&*is, "id" | "index" | "count" | "currentaddress" | "child" | "dropdowncount" | "customtypename") {
        return Err(mlua::Error::runtime(format!("{name} of an entry cannot be changed here")));
    }
    // Before a word about a wrong value: without leave that does not matter. An address asks for itself, as a table
    // script may say again what is there.
    if is != "address" {
        change(lua, |w| w.may_change(name))?;
    }
    let edit = |edit: RecordEdit| on_entry(lua, entry, |r| r.edit(edit)).map(|_| ());
    let choice_flag = |name| edit(RecordEdit::Flag { entry, part: "DropDownList", name, on: is_true(&value) });
    match &*is {
        "active" => set_active(lua, entry, is_true(&value)),
        "value" => set_value(lua, entry, &value),
        "address" => set_address(lua, entry, value, None),
        "description" => edit(RecordEdit::Description(entry, text(lua, value)?)),
        "script" => match on_entry(lua, entry, |r| Ok(kind_in(&r.table, entry)))? {
            EntryKind::Script => edit(RecordEdit::Set(entry, "AssemblerScript", Some(text(lua, value)?))),
            _ => Ok(()),
        },
        "type" => {
            let wanted = whole(lua, value)?;
            let own = change(lua, |w| Ok(w.process.as_ref().map_or(8, |p| p.pointer_size())))?;
            let var_type = match wanted {
                WIDE => "String",
                POINTER if own == 4 => "4 Bytes",
                POINTER => "8 Bytes",
                13 | 14 => return refuse(lua, format!("the type {wanted} of table entries")),
                _ => match TYPES.iter().find(|t| t.1 == wanted) {
                    Some(known) => known.0,
                    None => return Err(mlua::Error::runtime(format!("{wanted} is no type"))),
                },
            };
            on_entry(lua, entry, |r| {
                if r.is_in_use(entry) {
                    return Err("the type of a script that is on cannot be changed".into());
                }
                // Else its length would be lost, or its text.
                if r.table.value(entry, "VariableType").as_deref() == Some(var_type)
                    && !matches!(wanted, WIDE | POINTER)
                {
                    return Ok(());
                }
                r.active.remove(&entry);
                r.edit(RecordEdit::Type { entry, var_type, wide: wanted == WIDE, hex: wanted == POINTER })?;
                Ok(())
            })
        }
        "isgroupheader" => on_entry(lua, entry, |r| {
            let on = is_true(&value);
            if r.table.flag(entry, "GroupHeader") == on {
                return Ok(());
            }
            if r.is_in_use(entry) {
                return Err("a script that is on cannot become a group".into());
            }
            r.active.remove(&entry);
            r.edit(RecordEdit::Group(entry, on)).map(|_| ())
        }),
        "color" => {
            let n = whole(lua, value)?;
            let rgb = (0..=0xff_ffff).contains(&n).then_some([n as u8, (n >> 8) as u8, (n >> 16) as u8]);
            edit(RecordEdit::Color(entry, rgb))
        }
        "showashex" => edit(RecordEdit::Set(entry, "ShowAsHex", is_true(&value).then(|| "1".into()))),
        "showassigned" => {
            edit(RecordEdit::Set(entry, "ShowAsSigned", Some(if is_true(&value) { "1" } else { "0" }.into())))
        }
        "options" => {
            let wanted = text(lua, value)?.replace(['[', ']'], ",");
            for name in OPTIONS {
                let on = wanted.split(',').any(|w| w.trim().eq_ignore_ascii_case(name));
                if on != on_entry(lua, entry, |r| Ok(r.table.option(entry, name)))? {
                    edit(RecordEdit::Flag { entry, part: "Options", name, on })?;
                }
            }
            Ok(())
        }
        "parent" => {
            let parent = match &value {
                Value::Nil => None,
                Value::UserData(parent) => Some(parent.borrow::<Record>()?.0),
                _ => return Err(mlua::Error::runtime("an entry goes into another entry")),
            };
            on_entry(lua, entry, |r| {
                if let Some(parent) = parent {
                    r.there(parent)?;
                    if r.table.doc().is_inside(parent, entry) {
                        return Err("an entry cannot go inside itself".into());
                    }
                }
                r.edit(RecordEdit::Move(entry, parent)).map(|_| ())
            })
        }
        "dropdowndescriptiononly" => choice_flag("DescriptionOnly"),
        "dropdownreadonly" => choice_flag("ReadOnly"),
        "displayasdropdownlistitem" => choice_flag("DisplayValueAsItem"),
        _ => {
            unknown::<()>(lua, name)?;
            Err(mlua::Error::runtime(format!("an entry has no {name}")))
        }
    }
}

fn set_address(lua: &Lua, entry: NodeId, address: Value, offsets: Option<Value>) -> mlua::Result<()> {
    // Said again and again by the timers of table scripts.
    let is_same = change(lua, |w| {
        let there = w.records.as_ref().and_then(|r| r.table.value(entry, "Address"));
        let same = matches!(&address, Value::String(s) if there.as_deref() == s.to_str().ok().as_deref());
        Ok(w.block.as_ref().is_some_and(|b| b.is_table) && offsets.is_none() && same)
    })?;
    if is_same {
        return Ok(());
    }
    change(lua, |w| w.may_change("Address"))?;
    let address = match address {
        Value::Integer(at) => format!("{at:08X}"),
        Value::Number(at) => format!("{:08X}", at as i64),
        other => text(lua, other)?,
    };
    let offsets = match offsets {
        Some(Value::Table(all)) => (1..=all.raw_len().min(512))
            .map(|i| {
                let offset = whole(lua, all.raw_get(i)?)?;
                let sign = if offset < 0 { "-" } else { "" };
                Ok(format!("{sign}{:X}", offset.unsigned_abs()))
            })
            .collect::<mlua::Result<_>>()?,
        _ => Vec::new(),
    };
    on_entry(lua, entry, |r| {
        if r.table.value(entry, "Address").as_ref() == Some(&address) && r.table.offsets(entry) == offsets {
            return Ok(());
        }
        if kind_in(&r.table, entry) == EntryKind::Script {
            return Err("a script has no address".into());
        }
        r.active.remove(&entry);
        r.edit(RecordEdit::Address(entry, address, offsets)).map(|_| ())
    })
}

fn set_value(lua: &Lua, entry: NodeId, value: &Value) -> mlua::Result<()> {
    let (kind, inside) = on_entry(lua, entry, |r| {
        let is_for_all = r.table.option(entry, "moRecursiveSetValue");
        Ok((kind_in(&r.table, entry), if is_for_all { r.table.entries(Some(entry)) } else { Vec::new() }))
    })?;
    for child in inside {
        // Some may not take it, as tables expect.
        let _ = set_value(lua, child, value);
        change(lua, |w| w.on_time())?;
    }
    let (kind, style) = match kind {
        EntryKind::Value(kind, style) => (kind, style),
        EntryKind::Unknown(name) => return refuse(lua, format!("the type {name}")),
        _ => return Ok(()),
    };
    // 100.0 for a whole number, as it comes out of a division.
    let value = match value {
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => Value::Integer(*n as i64),
        other => other.clone(),
    };
    let text = text(lua, value)?;
    change(lua, |w| {
        let Some(at) = w.address_of(entry).map(|at| Value::Integer(at as i64)) else { return Ok(()) };
        let old = w.read(&at, kind.size()).unwrap_or_default();
        let bytes = kind.parse(&text, style, &old)?;
        if w.write("Value", &at, bytes.clone())? {
            let records = records(w)?;
            if records.active.contains(&entry) {
                records.size += bytes.len() + 64;
                if records.size > MOST_TEXT {
                    return Err("this Lua changes too much".into());
                }
                records.held.push((entry, bytes));
            }
        }
        Ok(())
    })
}

fn set_active(lua: &Lua, entry: NodeId, on: bool) -> mlua::Result<()> {
    let is_done = change(lua, |w| {
        let is_check = w.block.as_ref().is_some_and(|b| b.is_check);
        let records = records(w)?;
        // One that is being turned already does not start over: neither does the original turn it twice.
        if records.active.contains(&entry) == on || records.busy.contains(&entry) {
            return Ok(true);
        }
        if is_check {
            if on {
                records.active.insert(entry)
            } else {
                records.active.remove(&entry)
            };
        }
        Ok(is_check)
    })?;
    // As tables expect it is no mistake here when the other one fails. The user is told, and `Active` says so.
    if is_done { Ok(()) } else { wish(lua, vec![entry], on) }
}

/// What is on goes off first: nobody could turn it off afterwards.
fn delete(lua: &Lua, entry: NodeId) -> mlua::Result<()> {
    change(lua, |w| w.may_change("delete"))?;
    let on = on_entry(lua, entry, |r| Ok(on_inside(r, entry)))?;
    let is_check = change(lua, |w| Ok(w.block.as_ref().is_some_and(|b| b.is_check)))?;
    on_entry(lua, entry, |r| match r.busy.iter().any(|busy| r.table.doc().is_inside(*busy, entry)) {
        true => Err("an entry cannot be deleted while it is being turned on or off".into()),
        false => Ok(()),
    })?;
    if !on.is_empty() && !is_check {
        wish(lua, on, false)?;
    }
    on_entry(lua, entry, |r| {
        if let Some(on) = on_inside(r, entry).first().filter(|_| !is_check) {
            let name = r.table.description(*on);
            return Err(format!("{name} could not be turned off, so it was not deleted"));
        }
        r.edit(RecordEdit::Remove(entry)).map(|_| ())
    })
}

fn on_inside(r: &Records, entry: NodeId) -> Vec<NodeId> {
    r.active.iter().filter(|on| r.table.doc().is_inside(**on, entry)).copied().collect()
}

fn get_part(lua: &Lua, this: &PartOf, key: Value) -> mlua::Result<Value> {
    let PartOf(Some(entry), part) = *this else { return at_index(lua, key) };
    let index = lua.coerce_integer(key.clone())?.map(|i| usize::try_from(i).unwrap_or(usize::MAX));
    if let Some(index) = index {
        return match part {
            Part::Child => {
                let found = on_entry(lua, entry, |r| Ok(r.table.entries(Some(entry)).get(index).copied()))?;
                record(lua, found)
            }
            Part::Choice | Part::Label | Part::DropDownList => on_entry(lua, entry, |r| {
                Ok(r.choices(entry).get(index).map(|(value, label)| match part {
                    Part::Choice => value.clone(),
                    Part::Label => label.clone(),
                    _ => format!("{value}:{label}"),
                }))
            })?
            .into_lua(lua),
            _ => Ok(Value::Nil),
        };
    }
    let name = text(lua, key)?;
    let value = |of: &'static str| on_entry(lua, entry, |r| Ok(r.table.value(entry, of).unwrap_or_default()));
    let count = |of| value(of).map(|text| text.trim().parse::<i64>().unwrap_or(0));
    match (part, &*name.to_lowercase()) {
        (Part::DropDownList, "text") => value("DropDownList")?.into_lua(lua),
        (Part::DropDownList, "count") => on_entry(lua, entry, |r| Ok(r.choices(entry).len()))?.into_lua(lua),
        (Part::Binary, "startbit") => count("BitStart")?.into_lua(lua),
        (Part::Binary, "size") => count("BitLength")?.into_lua(lua),
        (Part::Text, "size") => count("Length")?.into_lua(lua),
        (Part::Text, "unicode") => (count("Unicode")? == 1).into_lua(lua),
        (Part::Bytes, "size") => count("ByteLength")?.into_lua(lua),
        _ => refuse(lua, format!("{name} in this part of table entries")),
    }
}

fn set_part(lua: &Lua, this: &PartOf, name: &str, value: Value) -> mlua::Result<()> {
    let PartOf(Some(entry), part) = *this else {
        return Err(mlua::Error::runtime("the address list cannot be changed this way"));
    };
    on_entry(lua, entry, |_| Ok(()))?;
    change(lua, |w| w.may_change(name))?;
    let (of, value) = match (part, &*name.to_lowercase()) {
        (Part::DropDownList, "text") => {
            let list = if value.is_nil() { String::new() } else { text(lua, value)? };
            ("DropDownList", Some(list).filter(|list| !list.trim().is_empty()))
        }
        (Part::Binary, "startbit") => ("BitStart", Some(whole(lua, value)?.clamp(0, 63).to_string())),
        (Part::Binary, "size") => ("BitLength", Some(whole(lua, value)?.clamp(1, 64).to_string())),
        (Part::Text, "size") => ("Length", Some(whole(lua, value)?.clamp(0, 1 << 16).to_string())),
        (Part::Text, "unicode") => ("Unicode", Some(if is_true(&value) { "1" } else { "0" }.into())),
        (Part::Bytes, "size") => ("ByteLength", Some(whole(lua, value)?.clamp(0, 1 << 16).to_string())),
        _ => return refuse(lua, format!("{name} in this part of table entries")),
    };
    on_entry(lua, entry, |r| {
        // Only what belongs to its type: The original would not write the others either.
        let wanted = match part {
            Part::Binary => Some("Binary"),
            Part::Text => Some("String"),
            Part::Bytes => Some("Array of byte"),
            _ => None,
        };
        if wanted.is_some() && r.table.value(entry, "VariableType").as_deref() != wanted {
            return Ok(());
        }
        r.edit(RecordEdit::Set(entry, of, value)).map(|_| ())
    })
}

/// What the code does to entries, as far as one can tell from reading it.
pub(crate) fn changes_in(code: &str) -> Vec<&'static str> {
    let parts = crate::lua::block::parts(code);
    let sets = SETS
        .into_iter()
        .filter(|name| parts.iter().any(|w| w.is_new && w.is_part && w.name.eq_ignore_ascii_case(&name[1..])));
    let calls = CALLS.into_iter().filter(|name| parts.iter().any(|w| w.is_called && w.name.eq_ignore_ascii_case(name)));
    sets.chain(calls).collect()
}

/// The same, but only in code that surely has to do with entries: `x.Value = 1` alone may be anything.
pub(crate) fn surely_changes(code: &str) -> bool {
    let names = ["memrec", "getAddressList", "AddressList", "memoryrecord_unfreeze", "memoryrecord_freeze"];
    crate::lua::block::parts(code).iter().any(|w| names.contains(&w.name)) && !changes_in(code).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_seen_in_the_code() {
        assert_eq!(changes_in("memrec.active = true a.VALUE= 1 -- b.Color = 1"), [".Active", ".Value"]);
        assert_eq!(changes_in("x:delete() memrec.setValue(1) y.Active == true"), ["setValue", "delete"]);
        assert!(!surely_changes("point.Value = 1") && !surely_changes("print(memrec.Value)"));
        assert!(surely_changes("getAddressList()[0].Active=false"));
    }
}
