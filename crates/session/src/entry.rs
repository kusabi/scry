//! What a table entry is, where it points and what is there.

use crate::{Comment, EntryChange, NamedFunction, Session};
use scry_core::Memory;
use scry_core::value::{Number, Style, ValueType};
use scry_table::{Field, NodeId, Table};
use std::collections::{HashMap, HashSet};

/// Windows gives no program memory below this.
const LOWEST: u64 = 0x1_0000;

#[derive(Clone, Debug, PartialEq)]
pub enum EntryKind {
    Group,
    Script,
    Value(ValueType, Style),
    /// A type we cannot read, by name.
    Unknown(String),
}

/// The type behind one of the original's names, including its usual big endian custom types.
pub fn named_type(name: &str) -> Option<ValueType> {
    if let Some(kind) = Number::ALL.into_iter().find(|n| n.name().eq_ignore_ascii_case(name)) {
        return Some(ValueType::number(kind));
    }
    let lower = name.to_lowercase();
    let short = lower.strip_suffix("big endian")?.trim();
    let kind = match short {
        "2 byte" | "2 bytes" => Number::Short,
        "4 byte" | "4 bytes" => Number::Int,
        "8 byte" | "8 bytes" => Number::Long,
        "float" => Number::Float,
        "double" => Number::Double,
        _ => return None,
    };
    Some(ValueType::Number { kind, big_endian: true })
}

pub fn field_type(field: &Field, pointer_size: usize) -> Option<(ValueType, Style)> {
    type_of(&field.var_type, field.size, &field.display, pointer_size)
}

/// How to read a field with this type, size and way of showing it.
pub fn type_of(var_type: &str, size: u32, display: &str, pointer_size: usize) -> Option<(ValueType, Style)> {
    let len = size as usize;
    let kind = match var_type {
        "Pointer" => ValueType::Pointer { size: pointer_size },
        "String" => ValueType::Text { len, wide: false, stop_at_zero: true },
        "Unicode String" => ValueType::Text { len: len / 2, wide: true, stop_at_zero: true },
        "Array of byte" => ValueType::Bytes { len },
        name => named_type(name)?,
    };
    let style = Style {
        signed: !display.eq_ignore_ascii_case("unsigned integer"),
        hex: display.eq_ignore_ascii_case("hexadecimal"),
    };
    Some((kind, style))
}

pub(crate) fn kind_in(t: &Table, entry: NodeId) -> EntryKind {
    let number = |name| t.value(entry, name).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
    let Some(name) = t.value(entry, "VariableType") else { return EntryKind::Group };
    let style = Style {
        signed: t.value(entry, "ShowAsSigned").is_none_or(|v| v.trim() != "0"),
        hex: t.flag(entry, "ShowAsHex"),
    };
    if t.flag(entry, "GroupHeader") && t.value(entry, "Address").is_none() {
        return EntryKind::Group;
    }
    let kind = match name.as_str() {
        "Auto Assembler Script" => return EntryKind::Script,
        "Array of byte" => ValueType::Bytes { len: number("ByteLength").min(1 << 16) },
        "String" => ValueType::Text {
            len: number("Length").min(1 << 16),
            wide: t.flag(entry, "Unicode"),
            stop_at_zero: t.value(entry, "ZeroTerminate").is_none_or(|v| v.trim() != "0"),
        },
        "Binary" => {
            ValueType::Bits { start: number("BitStart").min(63) as u8, len: number("BitLength").clamp(1, 64) as u8 }
        }
        "Custom" => {
            let custom = t.value(entry, "CustomType").unwrap_or_default();
            match named_type(custom.trim()) {
                Some(kind) => kind,
                None => return EntryKind::Unknown(custom),
            }
        }
        name => match named_type(name) {
            Some(kind) => kind,
            None => return EntryKind::Unknown(name.into()),
        },
    };
    EntryKind::Value(kind, style)
}

impl Session {
    pub fn kind(&self, entry: NodeId) -> EntryKind {
        kind_in(&self.table, entry)
    }

    /// Where the entry is right now. An address that starts with a sign counts from its parent.
    pub fn address(&mut self, entry: NodeId) -> Result<u64, String> {
        self.refresh_symbols();
        self.address_ready(entry)
    }

    fn address_ready(&self, entry: NodeId) -> Result<u64, String> {
        let text = self.table.value(entry, "Address").ok_or("it has no address")?;
        let text = text.trim();
        let mut base = self.eval_ready(text, 0)?;
        if text.starts_with(['+', '-']) {
            let parent = self.table.parent_entry(entry).ok_or("it has no parent to count from")?;
            base = base.wrapping_add(self.address_ready(parent)?);
        }
        let offsets = self.table.offsets(entry);
        self.with_context(0, |c| c.follow(c.wrap(base), &offsets))
    }

    /// Where an address comes to on the way: its base, then after each offset, the first that is followed first.
    /// Ends where a pointer leads nowhere. `entry` is what a leading sign counts from the parent of.
    pub fn steps(&mut self, entry: Option<NodeId>, address: &str, offsets: &[String]) -> Result<Vec<u64>, String> {
        self.refresh_symbols();
        let text = address.trim();
        let mut base = self.eval_ready(text, 0)?;
        if text.starts_with(['+', '-']) {
            let parent = entry.and_then(|e| self.table.parent_entry(e)).ok_or("it has no parent to count from")?;
            base = base.wrapping_add(self.address_ready(parent)?);
        }
        Ok(self.with_context(0, |c| {
            let mut steps = vec![c.wrap(base)];
            for offset in offsets {
                let at = steps[steps.len() - 1];
                if c.follow(at, &[String::new()]).is_ok_and(|to| to == 0) {
                    break;
                }
                match c.follow(at, std::slice::from_ref(offset)) {
                    Ok(next) => steps.push(next),
                    Err(_) => break,
                }
            }
            steps
        }))
    }

    pub fn read_value(&mut self, entry: NodeId) -> Option<String> {
        let EntryKind::Value(kind, style) = self.kind(entry) else { return None };
        let address = self.address(entry).ok()?;
        self.read_at(address, kind, style)
    }

    pub fn read_at(&self, address: u64, kind: ValueType, style: Style) -> Option<String> {
        let bytes = self.process.as_ref()?.read_vec(address, kind.size())?;
        Some(kind.format(&bytes, style))
    }

    /// Whether the value is held, or the script is on.
    pub fn is_active(&self, entry: NodeId) -> bool {
        self.frozen.contains_key(&entry)
            || self.active_groups.contains(&entry)
            || self.scripts.iter().any(|s| s.entry == entry)
    }

    /// The entry as it is now, to be changed.
    pub fn entry_change(&self, entry: NodeId) -> EntryChange {
        let t = &self.table;
        let text = |name| t.value(entry, name).unwrap_or_default();
        let var_type = text("VariableType");
        let length = if var_type == "Array of byte" { text("ByteLength") } else { text("Length") };
        EntryChange {
            description: t.description(entry),
            color: t.color(entry),
            address: text("Address"),
            offsets: t.offsets(entry).into_iter().rev().collect(),
            var_type: if var_type == "Custom" { text("CustomType") } else { var_type },
            length: length.trim().parse().unwrap_or(0),
            bits: (
                text("BitStart").trim().parse().unwrap_or(0),
                text("BitLength").trim().parse().unwrap_or(1),
                t.flag(entry, "ShowAsBinary"),
            ),
            wide: t.flag(entry, "Unicode"),
            hex: t.flag(entry, "ShowAsHex"),
            signed: t.value(entry, "ShowAsSigned").is_none_or(|v| v.trim() != "0"),
            script: text("AssemblerScript"),
            hotkeys: t.hotkeys(entry),
        }
    }

    /// What decides where a value is and how long: frozen bytes only fit as long as that stays.
    pub(crate) fn places_held(&self) -> Vec<(NodeId, EntryChange)> {
        let place = |entry: &NodeId| {
            let all = self.entry_change(*entry);
            let EntryChange { address, offsets, var_type, length, bits, wide, .. } = all;
            (*entry, EntryChange { address, offsets, var_type, length, bits, wide, ..Default::default() })
        };
        self.frozen.keys().filter(|e| self.table.doc().attached(**e)).map(place).collect()
    }

    pub(crate) fn edit_entry(&mut self, entry: NodeId, new: EntryChange) {
        let old = self.entry_change(entry);
        if new == old {
            return;
        }
        let kind = self.kind(entry);
        if (&new.address, &new.offsets, &new.var_type, new.length, new.bits)
            != (&old.address, &old.offsets, &old.var_type, old.length, old.bits)
        {
            self.frozen.remove(&entry);
        }
        self.table.edit(|e| {
            if new.description != old.description {
                e.set_description(entry, &new.description);
            }
            if new.color != old.color {
                e.set_color(entry, new.color);
            }
            if new.script != old.script {
                e.set(entry, "AssemblerScript", Some(&new.script));
            }
            if new.hotkeys != old.hotkeys {
                e.set_hotkeys(entry, &new.hotkeys);
            }
            if matches!(kind, EntryKind::Group | EntryKind::Script) {
                return;
            }
            if new.address != old.address {
                e.set(entry, "Address", Some(&new.address));
            }
            if new.offsets != old.offsets {
                e.set_offsets(entry, &new.offsets.iter().rev().cloned().collect::<Vec<_>>());
            }
            if new.var_type != old.var_type {
                let custom = new.var_type.ends_with("Endian");
                e.set(entry, "VariableType", Some(if custom { "Custom" } else { &new.var_type }));
                e.set(entry, "CustomType", custom.then_some(&*new.var_type));
                crate::set_length(e, entry, &new.var_type, Some(new.length.max(1)));
            } else if new.length != old.length && matches!(&*new.var_type, "String" | "Array of byte") {
                let name = if new.var_type == "Array of byte" { "ByteLength" } else { "Length" };
                e.set(entry, name, Some(&new.length.to_string()));
            }
            if new.var_type == "Binary" && (new.bits != old.bits || new.var_type != old.var_type) {
                let (start, length, binary) = new.bits;
                e.set(entry, "BitStart", Some(&start.to_string()));
                e.set(entry, "BitLength", Some(&length.max(1).to_string()));
                e.set(entry, "ShowAsBinary", Some(if binary { "1" } else { "0" }));
            }
            if new.var_type == "String" && (new.wide != old.wide || new.var_type != old.var_type) {
                e.set(entry, "Unicode", Some(if new.wide { "1" } else { "0" }));
            }
            if new.hex != old.hex {
                e.set_flag(entry, "ShowAsHex", new.hex);
            }
            if new.signed != old.signed {
                e.set(entry, "ShowAsSigned", Some(if new.signed { "1" } else { "0" }));
            }
        });
    }

    /// How the value of an entry like this would be read. None when that cannot be told.
    pub fn kind_of(change: &EntryChange) -> Option<(ValueType, Style)> {
        let style = Style { signed: change.signed, hex: change.hex };
        let len = change.length.min(1 << 16);
        let kind = match change.var_type.as_str() {
            "String" => ValueType::Text { len, wide: change.wide, stop_at_zero: true },
            "Array of byte" => ValueType::Bytes { len },
            "Binary" => ValueType::Bits { start: change.bits.0.min(63), len: change.bits.1.clamp(1, 64) },
            name => named_type(name)?,
        };
        Some((kind, style))
    }

    /// Where an entry with this address would be. `entry` is what a leading sign counts from the parent of.
    pub fn place_of(&mut self, entry: NodeId, change: &EntryChange) -> Result<u64, String> {
        self.refresh_symbols();
        let text = change.address.trim();
        let mut base = self.eval_ready(text, 0)?;
        if text.starts_with(['+', '-']) {
            let parent = self.table.parent_entry(entry).ok_or("it has no parent to count from")?;
            base = base.wrapping_add(self.address_ready(parent)?);
        }
        let offsets: Vec<String> = change.offsets.iter().rev().cloned().collect();
        self.with_context(0, |c| c.follow(c.wrap(base), &offsets))
    }

    /// Goes up with anything that [`Session::comments`] depends on.
    pub fn comments_revision(&self) -> (u64, u64, u64) {
        (self.table.revision(), self.process_revision, self.names_revision)
    }

    /// The functions that the table names, and those that its script names in this run of the program.
    pub fn named_functions(&mut self) -> Vec<NamedFunction> {
        self.refresh_symbols();
        let remarks = self.table_script.as_ref().map(|t| t.remarks()).unwrap_or_default();
        let said = |at: u64| remarks.get(&at).and_then(|r| r.header.as_deref());
        let mut out = Vec::new();
        for c in self.table.comments().into_iter().filter(|c| !c.header.trim().is_empty()) {
            let at = self.eval_ready(&c.address, 0).ok();
            // The script takes names away from where the function was in an earlier run.
            let (address, header) = match at.and_then(said) {
                Some("") => (None, c.header),
                Some(now) => (at, now.to_string()),
                None => (at, c.header),
            };
            out.push(NamedFunction { node: Some(c.node), place: c.address, address, header });
        }
        let listed: HashSet<u64> = out.iter().filter_map(|f| f.address).collect();
        let mut moved: HashMap<String, usize> =
            out.iter().enumerate().filter(|(_, f)| f.address.is_none()).map(|(i, f)| (f.header.clone(), i)).collect();
        let mut rest: Vec<(u64, String)> =
            remarks.into_iter().filter_map(|(at, r)| Some((at, r.header.filter(|h| !h.trim().is_empty())?))).collect();
        rest.sort_by_key(|(at, _)| *at);
        for (at, header) in rest.into_iter().filter(|(at, _)| !listed.contains(at)) {
            // Scripts keep what they cannot place yet where no program has anything.
            let address = (at >= LOWEST).then_some(at);
            match (moved.get(&header).copied(), address) {
                (Some(_), None) => {}
                (Some(i), address) => {
                    out[i].address = address;
                    moved.remove(&header);
                }
                (None, address) => {
                    out.push(NamedFunction { node: None, place: format!("{at:X}"), address, header });
                }
            }
        }
        out
    }

    /// The comment in the table of a function that the script has named here instead.
    pub(crate) fn comment_from_before(&mut self, address: u64) -> Option<NodeId> {
        let now = self.table_script.as_ref()?.remarks().remove(&address)?.header.filter(|h| !h.trim().is_empty())?;
        let is_it = |f: &NamedFunction| f.address == Some(address) && f.header == now;
        self.named_functions().into_iter().find(is_it)?.node
    }

    /// The notes on code and data, by address: the table's, and what its script says now.
    pub fn comments(&mut self) -> HashMap<u64, Comment> {
        self.refresh_symbols();
        let all = self.table.comments();
        let place = |c: scry_table::Comment| {
            Some((self.eval_ready(&c.address, 0).ok()?, Comment { comment: c.comment, header: c.header }))
        };
        let mut out: HashMap<u64, Comment> = all.into_iter().filter_map(place).collect();
        for (at, remark) in self.table_script.as_ref().map(|t| t.remarks()).unwrap_or_default() {
            let known = out.entry(at).or_default();
            if let Some(text) = remark.comment {
                known.comment = text;
            }
            if let Some(text) = remark.header {
                known.header = text;
            }
        }
        out.retain(|_, c| !c.comment.is_empty() || !c.header.is_empty());
        out
    }
}
