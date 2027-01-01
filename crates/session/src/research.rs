//! Changes to what is known about a game: types, their fields, and globals.

use crate::{Action, Session};
use scry_core::address::describe;
use scry_table::{NodeId, Place};

/// The top group of the table that holds the globals.
pub const GLOBALS: &str = "Globals";
/// Stands where the name of a global's type would be, as long as nobody knows it.
pub const UNKNOWN: &str = "Unknown";
const UNNAMED: &str = "Unnamed ";

/// What a field is to become.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldChange {
    pub offset: i64,
    pub var_type: String,
    pub size: u32,
    pub description: String,
    /// The type at the other end of a pointer.
    pub points_to: Option<String>,
}

/// What a global is to become.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlobalChange {
    pub name: String,
    /// The place of the global itself: for a pointer, where the pointer is. None leaves it as it is.
    pub address: Option<String>,
    pub var_type: String,
    /// The comment at its address: first its type, if it has one of ours, then notes.
    pub comment: String,
}

/// Whether a type still has the name it got by itself.
pub fn is_unnamed(name: &str) -> bool {
    name.strip_prefix(UNNAMED).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `text` with every whole word `old` replaced.
pub fn replace_word(text: &str, old: &str, new: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let (mut out, mut from) = (String::new(), 0);
    for (at, _) in text.match_indices(old) {
        let after = at + old.len();
        let inside = text[..at].chars().next_back().is_some_and(part) || text[after..].chars().next().is_some_and(part);
        if !inside && at >= from {
            out += &text[from..at];
            out += new;
            from = after;
        }
    }
    out + &text[from..]
}

/// The first line changed, the others as they were.
fn in_first_line(text: &str, change: impl Fn(&str) -> String) -> String {
    let end = text.find(['\r', '\n']).unwrap_or(text.len());
    change(&text[..end]) + &text[end..]
}

impl Session {
    /// Names for this many types that have none yet.
    pub fn unnamed(&self, count: u32) -> Vec<String> {
        let used = self.table.structures();
        let number = |name: &str| name.strip_prefix(UNNAMED).and_then(|n| n.parse::<u32>().ok());
        let last = used.iter().filter_map(|(_, name)| number(name)).max().unwrap_or(0);
        (1..=count).map(|n| format!("{UNNAMED}{}", last + n)).collect()
    }

    pub fn find_structure(&self, name: &str) -> Option<NodeId> {
        self.table.structures().into_iter().find(|(_, n)| n == name).map(|s| s.0)
    }

    /// Several changes as one step to undo. When one fails, the table stays as it was.
    pub(crate) fn together(&mut self, actions: Vec<Action>) -> Result<(), String> {
        let before = self.table.revision();
        let is_first = self.table.begin_step();
        let done = actions.into_iter().try_for_each(|action| self.apply(action));
        if is_first {
            self.table.end_step();
            if done.is_err() && self.table.revision() != before {
                self.table.undo();
            }
        }
        done
    }

    pub(crate) fn edit_field(
        &mut self,
        structure: &str,
        field: Option<NodeId>,
        change: FieldChange,
    ) -> Result<(), String> {
        let node = self.find_structure(structure);
        let old =
            node.zip(field).and_then(|(node, field)| self.table.fields(node).into_iter().find(|f| f.node == field));
        if field.is_some() && old.is_none() {
            return Err("this field is gone".into());
        }
        self.table.edit(|e| {
            let node = node.unwrap_or_else(|| e.add_structure(structure));
            let Some(old) = old else {
                let field = e.add_field(node, change.offset, &change.var_type, change.size, &change.description);
                e.set_attr(field, "ChildStruct", change.points_to.as_deref());
                return;
            };
            if old.offset != change.offset {
                e.move_field(old.node, change.offset);
            }
            if old.description != change.description {
                e.set_attr(old.node, "Description", (!change.description.is_empty()).then_some(&*change.description));
            }
            if old.var_type != change.var_type || old.size != change.size || old.child != change.points_to {
                let is_pointer = change.var_type == "Pointer";
                e.set_attr(old.node, "Vartype", Some(&change.var_type));
                e.set_attr(old.node, "Bytesize", Some(&change.size.to_string()));
                e.set_attr(old.node, "ChildStruct", change.points_to.as_deref());
                if old.size != change.size {
                    // So many of another size would reach further than anybody asked for.
                    e.set_attr(old.node, "RLECount", None);
                }
                if old.var_type != change.var_type {
                    e.set_attr(old.node, "Customtype", None);
                    let display = if is_pointer { "unsigned integer" } else { "signed integer" };
                    e.set_attr(old.node, "DisplayMethod", Some(display));
                    e.set_attr(old.node, "Nested", None);
                }
            }
        });
        Ok(())
    }

    pub(crate) fn remove_field(&mut self, field: NodeId) {
        self.table.edit(|e| e.remove(field));
    }

    pub(crate) fn remove_structure(&mut self, structure: NodeId) {
        self.table.edit(|e| e.remove(structure));
    }

    /// The address as comments have it. Without the game it is what the entry says.
    fn comment_place(&mut self, entry: NodeId) -> (Option<NodeId>, String) {
        let own = self.table.value(entry, "Address").unwrap_or_default();
        let at = self.address(entry).ok();
        let plain = |text: &str| text.replace('"', "").to_lowercase();
        let all = self.table.comments();
        let found = all.into_iter().find(|c| match at {
            Some(at) => self.eval(&c.address) == Ok(at),
            None => plain(&c.address) == plain(&own),
        });
        // Bare digits mean something else in the next run, what the entry says may not.
        let place = at.map(|at| describe(at, &self.modules)).filter(|_| self.table.offsets(entry).is_empty());
        let is_bare = place.as_ref().is_none_or(|p| p.bytes().all(|b| b.is_ascii_hexdigit()));
        let is_own = is_bare && !own.trim().is_empty() && !own.trim().starts_with(['+', '-']);
        let place = place.filter(|_| !is_own).or(at.map(|at| format!("{at:X}")).filter(|_| !is_own)).unwrap_or(own);
        (found.map(|c| c.node), place)
    }

    /// Another global at the same place, which what is said there is about as well.
    fn is_shared(&mut self, entry: NodeId) -> bool {
        let groups = self.table.entries(None).into_iter().filter(|e| self.table.description(*e) == GLOBALS);
        let mut stack: Vec<NodeId> = groups.collect();
        let at = self.address(entry).ok();
        let own = self.table.value(entry, "Address");
        while let Some(other) = stack.pop() {
            stack.extend(self.table.entries(Some(other)));
            let address = self.table.value(other, "Address");
            let is_same = if at.is_some() { self.address(other).ok() == at } else { address == own };
            if other != entry && address.is_some() && is_same {
                return true;
            }
        }
        false
    }

    /// For a global that goes away.
    fn forget_text_at(&mut self, entry: NodeId) {
        if !self.is_shared(entry) {
            self.set_text_at(entry, "");
        }
    }

    fn set_text_at(&mut self, entry: NodeId, text: &str) {
        let (existing, place) = self.comment_place(entry);
        if let Ok(at) = self.address(entry) {
            self.forget_remark(at);
        }
        let header = self.table.comments().into_iter().find(|c| Some(c.node) == existing).map(|c| c.header);
        if existing.is_some() || !text.is_empty() {
            self.table.edit(|e| e.set_comment(existing, &place, text, &header.unwrap_or_default()));
        }
    }

    pub(crate) fn edit_global(&mut self, entry: Option<NodeId>, change: GlobalChange) -> Result<(), String> {
        let before = self.table.revision();
        let is_new = entry.is_none();
        let entry = match entry {
            Some(entry) => {
                let mut new = self.entry_change(entry);
                if let Some(address) = change.address {
                    // What was said about the old place is about this global.
                    self.forget_text_at(entry);
                    new.address = address;
                    new.offsets.clear();
                }
                new.description = change.name;
                if new.var_type != change.var_type {
                    new.var_type = change.var_type;
                    new.hex = false;
                }
                self.edit_entry(entry, new);
                entry
            }
            None => {
                let group = self.table.entries(None).into_iter().find(|e| self.table.description(*e) == GLOBALS);
                self.table.edit(|e| {
                    let group = group.unwrap_or_else(|| {
                        let group = e.add_entry(Place::Inside(None), GLOBALS);
                        e.set_flag(group, "GroupHeader", true);
                        group
                    });
                    let entry = e.add_entry(Place::Inside(Some(group)), &change.name);
                    e.set(entry, "VariableType", Some(&change.var_type));
                    crate::set_length(e, entry, &change.var_type, None);
                    e.set(entry, "Address", change.address.as_deref());
                    entry
                })
            }
        };
        let (existing, _) = self.comment_place(entry);
        let said = self.table.comments().into_iter().find(|c| Some(c.node) == existing).map(|c| c.comment);
        // A second global at a place does not take away the notes of the first.
        let is_said = said.as_ref().and_then(|t| t.lines().next()) == Some(change.comment.as_str());
        if !(is_new && is_said) {
            self.set_text_at(entry, &change.comment);
        }
        self.table.join_since(before);
        Ok(())
    }

    pub(crate) fn remove_global(&mut self, entry: NodeId) {
        let before = self.table.revision();
        self.forget_text_at(entry);
        self.table.edit(|e| e.remove_entry(entry));
        self.drop_missing();
        self.table.join_since(before);
    }

    /// Everything that names the type follows, except scripts: those are said to be left alone.
    pub(crate) fn rename_structure(&mut self, structure: NodeId, name: &str) -> Result<(), String> {
        let name = name.trim();
        let old = self.table.structures().into_iter().find(|s| s.0 == structure).map(|s| s.1);
        let old = old.ok_or("this type is gone")?;
        if name.is_empty() {
            return Err("a type needs a name".into());
        }
        if name == old {
            return Ok(());
        }
        if self.find_structure(name).is_some() {
            return Err(format!("there is a type called {name} already"));
        }
        let comments = self.table.comments();
        self.table.edit(|e| {
            e.rename_structure(structure, name);
            for c in comments {
                // The first line says what a global is, and what a function takes. Notes are the user's own words.
                let comment = in_first_line(&c.comment, |line| match line.trim().trim_end_matches('*').trim() == old {
                    true => line.replacen(&old, name, 1),
                    false => line.into(),
                });
                let header = in_first_line(&c.header, |line| replace_word(line, &old, name));
                if comment != c.comment || header != c.header {
                    e.set_comment(Some(c.node), &c.address, &comment, &header);
                }
            }
        });
        let scripts = self.table.all_entries().into_iter().filter_map(|e| self.table.value(e, "AssemblerScript"));
        let mention = scripts.chain(self.table.lua_script()).filter(|t| replace_word(t, &old, "") != **t).count();
        if mention > 0 {
            let scripts = if mention == 1 { "1 script mentions" } else { &format!("{mention} scripts mention") };
            self.say(format!("{scripts} {old}: look whether it has to become {name} there too"), false);
        }
        Ok(())
    }
}
