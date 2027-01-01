//! The typed view: entries, structures, comments, and symbols.

use crate::xml::{Document, NodeId, ParseError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const EMPTY: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<CheatTable CheatEngineTableVersion=\"52\">\r\n  <CheatEntries/>\r\n  <UserdefinedSymbols/>\r\n</CheatTable>\r\n";
const UNDO_STEPS: usize = 40;

/// The order the original writes an entry's elements in.
pub(crate) const ENTRY_ORDER: &[&str] = &[
    "ID",
    "Description",
    "Options",
    "LastState",
    "DropDownList",
    "DropDownListLink",
    "ShowAsHex",
    "ShowAsBinary",
    "ShowAsSigned",
    "Color",
    "GroupHeader",
    "VariableType",
    "CustomType",
    "ByteLength",
    "BitStart",
    "BitLength",
    "Length",
    "Unicode",
    "CodePage",
    "ZeroTerminate",
    "AssemblerScript",
    "Address",
    "Offsets",
    "Hotkeys",
    "CheatEntries",
];
const ROOT_ORDER: &[&str] = &[
    "Forms",
    "Files",
    "CheatEntries",
    "CheatCodes",
    "UserdefinedSymbols",
    "Structures",
    "Comments",
    "LuaScript",
    "DisassemblerComments",
];

#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Encoding,
    Xml(ParseError),
    NotATable(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "{e}"),
            LoadError::Encoding => write!(f, "the file is not UTF-8 text (a protected trainer?)"),
            LoadError::Xml(e) => write!(f, "{e}"),
            LoadError::NotATable(root) => write!(f, "not a cheat table: its root element is <{root}>"),
        }
    }
}

impl std::error::Error for LoadError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropDown {
    pub choices: Vec<Choice>,
    pub read_only: bool,
    pub description_only: bool,
    pub show_as_item: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub node: NodeId,
    pub offset: i64,
    pub var_type: String,
    pub size: u32,
    pub description: String,
    pub display: String,
    /// The name of a type that the original does not have of its own, when `var_type` is "Custom".
    pub custom: Option<String>,
    pub child: Option<String>,
    pub nested: bool,
    /// How many equal fields follow each other from this offset.
    pub repeat: u32,
}

/// A text that belongs to the whole table, where the original keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableText {
    /// What the table says about itself.
    Comments,
    LuaScript,
}

impl TableText {
    fn element(self) -> &'static str {
        match self {
            TableText::Comments => "Comments",
            TableText::LuaScript => "LuaScript",
        }
    }

    /// As the original writes it: each line ended, and no element for no text.
    fn stored(text: &str) -> Option<String> {
        let mut text = text.replace("\r\n", "\n");
        if text.trim().is_empty() {
            return None;
        }
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Some(text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub node: NodeId,
    pub address: String,
    pub comment: String,
    pub header: String,
}

pub struct Table {
    doc: Document,
    pub path: Option<PathBuf>,
    /// Goes up with every change.
    revision: u64,
    saved: u64,
    undo: Vec<(Document, u64)>,
    redo: Vec<(Document, u64)>,
    /// While several changes are to be one step, whether there was one already.
    step: Option<bool>,
}

impl Default for Table {
    fn default() -> Self {
        Self::parse(EMPTY).expect("the empty table is valid")
    }
}

impl Table {
    pub fn parse(source: &str) -> Result<Self, LoadError> {
        let doc = Document::parse(source).map_err(LoadError::Xml)?;
        let root = doc.name(doc.root());
        if root != "CheatTable" {
            return Err(LoadError::NotATable(root.into()));
        }
        Ok(Table { doc, path: None, revision: 0, saved: 0, undo: Vec::new(), redo: Vec::new(), step: None })
    }

    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let bytes = std::fs::read(path).map_err(LoadError::Io)?;
        let mut table = Self::parse(std::str::from_utf8(&bytes).map_err(|_| LoadError::Encoding)?)?;
        table.path = Some(path.into());
        Ok(table)
    }

    /// Writes next to the target first, so a failed save cannot damage the old file.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let mut temp = path.as_os_str().to_owned();
        temp.push(".saving");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, self.doc.write())?;
        std::fs::rename(&temp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })?;
        self.path = Some(path.into());
        self.saved = self.revision;
        Ok(())
    }

    pub fn to_xml(&self) -> String {
        self.doc.write()
    }

    /// The same as it is now, without what was done before. New entries get the same `NodeId` in both.
    pub fn copy(&self) -> Table {
        let doc = self.doc.clone();
        Table { doc, path: None, revision: self.revision, saved: self.saved, undo: vec![], redo: vec![], step: None }
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_changed(&self) -> bool {
        self.revision != self.saved
    }

    /// What it holds is in no file, such as a restored copy.
    pub fn mark_unsaved(&mut self) {
        // No revision ever is this one.
        self.saved = u64::MAX;
    }

    // --- Changing -----------------------------------------------------------

    /// One undoable step.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Edit) -> R) -> R {
        if self.step != Some(true) {
            self.undo.push((self.doc.clone(), self.revision));
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
        }
        self.step = self.step.map(|_| true);
        self.redo.clear();
        // Never a number an undone step had: `saved` may still point at that one.
        self.revision = self.next_revision();
        change(&mut Edit { doc: &mut self.doc })
    }

    /// All changes from here on are one step to undo, however many, until `end_step`. False when that was so already:
    /// then it is not for the caller to end.
    pub fn begin_step(&mut self) -> bool {
        let is_first = self.step.is_none();
        self.step.get_or_insert(false);
        is_first
    }

    pub fn end_step(&mut self) {
        self.step = None;
    }

    fn next_revision(&self) -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn undo(&mut self) -> bool {
        let Some((doc, revision)) = self.undo.pop() else { return false };
        self.redo.push((std::mem::replace(&mut self.doc, doc), self.revision));
        self.revision = revision;
        true
    }

    /// Makes one step to undo of everything since the table had this revision.
    pub fn join_since(&mut self, revision: u64) {
        if let Some(first) = self.undo.iter().position(|step| step.1 == revision) {
            self.undo.truncate(first + 1);
        }
    }

    pub fn redo(&mut self) -> bool {
        let Some((doc, revision)) = self.redo.pop() else { return false };
        self.undo.push((std::mem::replace(&mut self.doc, doc), self.revision));
        self.revision = revision;
        true
    }

    /// What undo would bring back.
    pub fn before(&self) -> Option<&Document> {
        self.undo.last().map(|step| &step.0)
    }

    /// What redo would bring back.
    pub fn after(&self) -> Option<&Document> {
        self.redo.last().map(|step| &step.0)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // --- Entries ------------------------------------------------------------

    /// The entries inside an entry, or the top ones for `None`.
    pub fn entries(&self, parent: Option<NodeId>) -> Vec<NodeId> {
        let holder = self.doc.child(parent.unwrap_or(self.doc.root()), "CheatEntries");
        holder.map_or(Vec::new(), |h| self.doc.elements(h).filter(|e| self.doc.name(*e) == "CheatEntry").collect())
    }

    /// Every entry, parents before their children.
    pub fn all_entries(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = self.entries(None);
        stack.reverse();
        while let Some(entry) = stack.pop() {
            out.push(entry);
            stack.extend(self.entries(Some(entry)).into_iter().rev());
        }
        out
    }

    pub fn has_children(&self, entry: NodeId) -> bool {
        self.doc.child(entry, "CheatEntries").is_some_and(|h| self.doc.elements(h).next().is_some())
    }

    pub fn parent_entry(&self, entry: NodeId) -> Option<NodeId> {
        let holder = self.doc.parent(entry)?;
        self.doc.parent(holder).filter(|p| self.doc.name(*p) == "CheatEntry")
    }

    /// Any of an entry's plain values by element name.
    pub fn value(&self, entry: NodeId, name: &str) -> Option<String> {
        self.doc.child_text(entry, name)
    }

    pub fn flag(&self, entry: NodeId, name: &str) -> bool {
        self.value(entry, name).is_some_and(|v| v.trim() == "1")
    }

    pub fn option(&self, entry: NodeId, name: &str) -> bool {
        self.doc.child(entry, "Options").and_then(|o| self.doc.attr(o, name)).is_some_and(|v| v == "1")
    }

    pub fn id(&self, entry: NodeId) -> Option<i64> {
        self.value(entry, "ID")?.trim().parse().ok()
    }

    pub fn description(&self, entry: NodeId) -> String {
        unquote(self.value(entry, "Description").unwrap_or_default())
    }

    /// Red, green, blue. The file has them the other way round.
    pub fn color(&self, entry: NodeId) -> Option<[u8; 3]> {
        let n = u32::from_str_radix(self.value(entry, "Color")?.trim(), 16).ok()?;
        Some([n as u8, (n >> 8) as u8, (n >> 16) as u8])
    }

    /// In file order: the first one is added last.
    pub fn offsets(&self, entry: NodeId) -> Vec<String> {
        let holder = self.doc.child(entry, "Offsets");
        holder.map_or(Vec::new(), |h| self.doc.elements(h).map(|o| self.doc.text(o)).collect())
    }

    /// The entries that others can borrow a drop-down list from, by description.
    pub fn drop_down_sources(&self) -> HashMap<String, NodeId> {
        let mut out = HashMap::new();
        for entry in self.all_entries() {
            if self.doc.child(entry, "DropDownList").is_some() {
                out.entry(self.description(entry)).or_insert(entry);
            }
        }
        out
    }

    /// The choices for an entry's value, its own or linked ones.
    pub fn drop_down(&self, entry: NodeId, sources: &HashMap<String, NodeId>) -> Option<DropDown> {
        let linked = self.value(entry, "DropDownListLink").and_then(|link| sources.get(&link).copied());
        let list = self.doc.child(linked.unwrap_or(entry), "DropDownList")?;
        let on = |name| self.doc.attr(list, name).is_some_and(|v| v == "1");
        let text = self.doc.text(list);
        let choices = text.lines().filter_map(|line| {
            let (value, label) = line.split_once(':')?;
            Some(Choice { value: value.trim().into(), label: label.trim().into() })
        });
        Some(DropDown {
            choices: choices.collect(),
            read_only: on("ReadOnly"),
            description_only: on("DescriptionOnly"),
            show_as_item: on("DisplayValueAsItem"),
        })
    }

    /// Name and address of each symbol the user defined.
    pub fn symbols(&self) -> Vec<(String, String)> {
        let holder = self.doc.child(self.doc.root(), "UserdefinedSymbols");
        let entries = holder.into_iter().flat_map(|h| self.doc.elements(h));
        entries.filter_map(|s| Some((self.doc.child_text(s, "Name")?, self.doc.child_text(s, "Address")?))).collect()
    }

    pub fn lua_script(&self) -> Option<String> {
        self.doc.child_text(self.doc.root(), "LuaScript").filter(|s| !s.trim().is_empty())
    }

    /// Empty when the table has none.
    pub fn text_of(&self, part: TableText) -> String {
        self.doc.child_text(self.doc.root(), part.element()).unwrap_or_default()
    }

    /// Whether `set_text_of` with this text would change the file.
    pub fn changes_text(&self, part: TableText, text: &str) -> bool {
        let old = self.text_of(part);
        old != text && TableText::stored(text).unwrap_or_default() != old
    }

    // --- Structures ---------------------------------------------------------

    pub fn structures(&self) -> Vec<(NodeId, String)> {
        let holder = self.doc.child(self.doc.root(), "Structures");
        let all = holder.into_iter().flat_map(|h| self.doc.elements(h));
        all.map(|s| (s, self.doc.attr(s, "Name").unwrap_or_default())).collect()
    }

    pub fn fields(&self, structure: NodeId) -> Vec<Field> {
        let holder = self.doc.child(structure, "Elements");
        let mut fields: Vec<_> = holder
            .into_iter()
            .flat_map(|h| self.doc.elements(h))
            .map(|node| {
                let attr = |name| self.doc.attr(node, name).unwrap_or_default();
                Field {
                    node,
                    offset: attr("Offset").parse().unwrap_or(0),
                    var_type: attr("Vartype"),
                    size: attr("Bytesize").parse().unwrap_or(0),
                    description: attr("Description"),
                    display: attr("DisplayMethod"),
                    custom: self.doc.attr(node, "Customtype").filter(|name| !name.is_empty()),
                    child: self.doc.attr(node, "ChildStruct"),
                    nested: attr("Nested") == "1",
                    repeat: attr("RLECount").parse().unwrap_or(1).max(1),
                }
            })
            .collect();
        fields.sort_by_key(|f| f.offset);
        fields
    }

    pub fn comments(&self) -> Vec<Comment> {
        let holder = self.doc.child(self.doc.root(), "DisassemblerComments");
        let all = holder.into_iter().flat_map(|h| self.doc.elements(h));
        all.map(|node| {
            let text = |name| self.doc.child_text(node, name).unwrap_or_default();
            Comment { node, address: text("Address"), comment: text("Comment"), header: text("Header") }
        })
        .collect()
    }
}

/// The original puts quotes around descriptions without escaping the ones inside.
fn unquote(text: String) -> String {
    match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(inner) => inner.into(),
        None => text,
    }
}

/// Where an entry goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Last inside an entry, or last of all.
    Inside(Option<NodeId>),
    Before(NodeId),
    After(NodeId),
}

/// The changes one undoable step can make.
pub struct Edit<'a> {
    pub(crate) doc: &'a mut Document,
}

impl Edit<'_> {
    pub(crate) fn ordered_child(&mut self, parent: NodeId, name: &str, order: &[&str]) -> NodeId {
        if let Some(found) = self.doc.child(parent, name) {
            return found;
        }
        let rank = |n: &str| order.iter().position(|o| *o == n);
        let own = rank(name);
        let before = own.and_then(|own| {
            self.doc.elements(parent).find(|e| rank(self.doc.name(*e)).is_some_and(|other| other > own))
        });
        let child = self.doc.create(name);
        self.doc.insert(parent, child, before);
        child
    }

    /// Sets a plain value of an entry, or removes it.
    pub fn set(&mut self, entry: NodeId, name: &str, value: Option<&str>) {
        match value {
            Some(value) => {
                let node = self.ordered_child(entry, name, ENTRY_ORDER);
                self.doc.set_text(node, value);
            }
            None => {
                if let Some(node) = self.doc.child(entry, name) {
                    self.doc.detach(node);
                }
            }
        }
    }

    pub fn set_flag(&mut self, entry: NodeId, name: &str, on: bool) {
        self.set(entry, name, if on { Some("1") } else { None });
    }

    /// Turns on something that an entry has as an attribute, in `Options` or `DropDownList`.
    pub fn set_part_flag(&mut self, entry: NodeId, part: &str, name: &str, on: bool) {
        if !on && self.doc.child(entry, part).is_none() {
            return;
        }
        let node = self.ordered_child(entry, part, ENTRY_ORDER);
        self.doc.set_attr(node, name, on.then_some("1"));
    }

    /// A group option. Like the original, no `Options` when there is none.
    pub fn set_option(&mut self, entry: NodeId, name: &str, on: bool) {
        self.set_part_flag(entry, "Options", name, on);
        if let Some(options) = self.doc.child(entry, "Options")
            && !self.doc.has_attrs(options)
        {
            self.doc.detach(options);
        }
    }

    pub fn set_description(&mut self, entry: NodeId, text: &str) {
        self.set(entry, "Description", Some(&format!("\"{text}\"")));
    }

    pub fn set_color(&mut self, entry: NodeId, rgb: Option<[u8; 3]>) {
        let text = rgb.map(|[r, g, b]| format!("{b:02X}{g:02X}{r:02X}"));
        self.set(entry, "Color", text.as_deref());
    }

    pub fn set_offsets(&mut self, entry: NodeId, offsets: &[String]) {
        self.set(entry, "Offsets", None);
        if offsets.is_empty() {
            return;
        }
        let holder = self.ordered_child(entry, "Offsets", ENTRY_ORDER);
        for offset in offsets {
            let node = self.doc.create("Offset");
            self.doc.set_text(node, offset);
            self.doc.insert(holder, node, None);
        }
    }

    fn slot(&mut self, place: Place) -> (NodeId, Option<NodeId>) {
        match place {
            Place::Inside(parent) => {
                let (parent, order) = match parent {
                    Some(entry) => (entry, ENTRY_ORDER),
                    None => (self.doc.root(), ROOT_ORDER),
                };
                (self.ordered_child(parent, "CheatEntries", order), None)
            }
            Place::Before(entry) => (self.doc.parent(entry).expect("an entry has a holder"), Some(entry)),
            Place::After(entry) => {
                let holder = self.doc.parent(entry).expect("an entry has a holder");
                let next = self.doc.elements(holder).skip_while(|e| *e != entry).nth(1);
                (holder, next)
            }
        }
    }

    fn all_ids(&self) -> std::collections::HashSet<i64> {
        fn walk(doc: &Document, holder: Option<NodeId>, out: &mut std::collections::HashSet<i64>) {
            for entry in holder.into_iter().flat_map(|h| doc.elements(h)) {
                out.extend(doc.child_text(entry, "ID").and_then(|t| t.trim().parse::<i64>().ok()));
                walk(doc, doc.child(entry, "CheatEntries"), out);
            }
        }
        let mut out = Default::default();
        walk(self.doc, self.doc.child(self.doc.root(), "CheatEntries"), &mut out);
        out
    }

    pub fn add_entry(&mut self, place: Place, description: &str) -> NodeId {
        let id = self.all_ids().into_iter().max().map_or(0, |id| id + 1);
        let entry = self.doc.create("CheatEntry");
        let (holder, before) = self.slot(place);
        self.doc.insert(holder, entry, before);
        self.set(entry, "ID", Some(&id.to_string()));
        self.set_description(entry, description);
        entry
    }

    pub fn remove_entry(&mut self, entry: NodeId) {
        let holder = self.doc.parent(entry);
        self.doc.detach(entry);
        self.drop_empty_holder(holder);
    }

    /// An entry without children has no `<CheatEntries>`; the table itself keeps it.
    fn drop_empty_holder(&mut self, holder: Option<NodeId>) {
        if let Some(holder) = holder
            && self.doc.elements(holder).next().is_none()
            && self.doc.parent(holder).is_some_and(|p| self.doc.name(p) == "CheatEntry")
        {
            self.doc.detach(holder);
        }
    }

    /// Does nothing when the entry would end up inside itself.
    pub fn move_entry(&mut self, entry: NodeId, place: Place) -> bool {
        let target = match place {
            Place::Inside(target) => target,
            Place::Before(target) | Place::After(target) => Some(target),
        };
        if target.is_some_and(|t| self.doc.is_inside(t, entry)) {
            return false;
        }
        let old = self.doc.parent(entry);
        self.doc.detach(entry);
        let (holder, before) = self.slot(place);
        self.doc.insert(holder, entry, before);
        self.drop_empty_holder(old);
        true
    }

    /// Adds the entries of another table, for instance from the clipboard. IDs that
    /// are taken get a new number.
    pub fn paste(&mut self, from: &Table, place: Place) -> Vec<NodeId> {
        let mut ids = self.all_ids();
        let mut added = Vec::new();
        for entry in from.entries(None) {
            let copy = self.doc.import(&from.doc, entry);
            let (holder, before) = match added.last() {
                Some(last) => self.slot(Place::After(*last)),
                None => self.slot(place),
            };
            self.doc.insert(holder, copy, before);
            self.renumber(copy, &mut ids);
            added.push(copy);
        }
        added
    }

    fn renumber(&mut self, entry: NodeId, ids: &mut std::collections::HashSet<i64>) {
        let own = self.doc.child_text(entry, "ID").and_then(|t| t.trim().parse::<i64>().ok());
        if !own.is_some_and(|id| ids.insert(id)) {
            let id = ids.iter().max().map_or(0, |id| id + 1);
            ids.insert(id);
            self.set(entry, "ID", Some(&id.to_string()));
        }
        let children: Vec<_> =
            self.doc.child(entry, "CheatEntries").into_iter().flat_map(|h| self.doc.elements(h)).collect();
        for child in children {
            self.renumber(child, ids);
        }
    }

    // --- Structures and comments ----------------------------------------------

    /// Only when `Table::changes_text`, or a text without an end of its last line gets one.
    pub fn set_text_of(&mut self, part: TableText, text: &str) {
        match TableText::stored(text) {
            Some(text) => {
                let node = self.ordered_child(self.doc.root(), part.element(), ROOT_ORDER);
                self.doc.set_text(node, &text);
            }
            None => {
                if let Some(node) = self.doc.child(self.doc.root(), part.element()) {
                    self.doc.detach(node);
                }
            }
        }
    }

    pub fn add_structure(&mut self, name: &str) -> NodeId {
        let holder = self.ordered_child(self.doc.root(), "Structures", ROOT_ORDER);
        if self.doc.attr(holder, "StructVersion").is_none() {
            self.doc.set_attr(holder, "StructVersion", Some("2"));
        }
        let node = self.doc.create("Structure");
        for (key, value) in [
            ("Name", name),
            ("AutoFill", "0"),
            ("AutoCreate", "1"),
            ("DefaultHex", "0"),
            ("AutoDestroy", "0"),
            ("DoNotSaveLocal", "0"),
            ("RLECompression", "1"),
            ("AutoCreateStructsize", "4096"),
        ] {
            self.doc.set_attr(node, key, Some(value));
        }
        self.doc.insert(holder, node, None);
        let elements = self.doc.create("Elements");
        self.doc.insert(node, elements, None);
        node
    }

    pub fn remove(&mut self, node: NodeId) {
        self.doc.detach(node);
    }

    pub fn add_field(
        &mut self,
        structure: NodeId,
        offset: i64,
        var_type: &str,
        size: u32,
        description: &str,
    ) -> NodeId {
        let holder = self.ordered_child(structure, "Elements", &["Elements"]);
        let node = self.doc.create("Element");
        let display = if var_type == "Pointer" { "unsigned integer" } else { "signed integer" };
        for (key, value) in [
            ("Offset", offset.to_string()),
            ("Vartype", var_type.into()),
            ("Bytesize", size.to_string()),
            ("OffsetHex", format!("{offset:08X}")),
            ("Description", description.into()),
            ("DisplayMethod", display.into()),
        ] {
            self.doc.set_attr(node, key, Some(&value));
        }
        self.insert_field(holder, node, offset);
        node
    }

    fn insert_field(&mut self, holder: NodeId, node: NodeId, offset: i64) {
        let before = self.doc.elements(holder).find(|e| {
            self.doc.attr(*e, "Offset").and_then(|o| o.parse::<i64>().ok()).is_some_and(|other| other > offset)
        });
        self.doc.insert(holder, node, before);
    }

    /// Gives a field another offset, and its place among the others.
    pub fn move_field(&mut self, field: NodeId, offset: i64) {
        let Some(holder) = self.doc.parent(field) else { return };
        self.doc.set_attr(field, "Offset", Some(&offset.to_string()));
        self.doc.set_attr(field, "OffsetHex", Some(&format!("{offset:08X}")));
        self.doc.detach(field);
        self.insert_field(holder, field, offset);
    }

    pub fn set_attr(&mut self, node: NodeId, name: &str, value: Option<&str>) {
        self.doc.set_attr(node, name, value);
    }

    /// Empty texts are removed, and the whole comment once nothing is left.
    pub fn set_comment(&mut self, existing: Option<NodeId>, address: &str, comment: &str, header: &str) {
        if comment.is_empty() && header.is_empty() {
            if let Some(node) = existing {
                let holder = self.doc.parent(node);
                self.doc.detach(node);
                if let Some(h) = holder.filter(|h| self.doc.elements(*h).next().is_none()) {
                    self.doc.detach(h);
                }
            }
            return;
        }
        let node = existing.unwrap_or_else(|| {
            let holder = self.ordered_child(self.doc.root(), "DisassemblerComments", ROOT_ORDER);
            let node = self.doc.create("DisassemblerComment");
            self.doc.insert(holder, node, None);
            node
        });
        const ORDER: &[&str] = &["Address", "Comment", "Header"];
        for (name, text) in [("Address", address), ("Comment", comment), ("Header", header)] {
            if !text.is_empty() {
                let child = self.ordered_child(node, name, ORDER);
                self.doc.set_text(child, text);
            } else if let Some(child) = self.doc.child(node, name) {
                self.doc.detach(child);
            }
        }
    }

    /// Renames a structure along with the fields that name it.
    pub fn rename_structure(&mut self, structure: NodeId, name: &str) {
        let Some(old) = self.doc.attr(structure, "Name") else { return };
        self.doc.set_attr(structure, "Name", Some(name));
        let holder = self.doc.child(self.doc.root(), "Structures");
        let structures: Vec<_> = holder.into_iter().flat_map(|h| self.doc.elements(h)).collect();
        // With two of the same name nothing says which one a reference means.
        if structures.iter().any(|s| self.doc.attr(*s, "Name").as_ref() == Some(&old)) {
            return;
        }
        let mut refs = Vec::new();
        for s in structures {
            for elements in self.doc.elements(s) {
                refs.extend(self.doc.elements(elements).map(|f| (f, "ChildStruct")));
            }
        }
        for (node, attr) in refs {
            if self.doc.attr(node, attr).as_ref() == Some(&old) {
                self.doc.set_attr(node, attr, Some(name));
            }
        }
    }
}

/// The entries as a table of their own, the way the original puts them on the clipboard.
pub fn copy_entries(table: &Table, entries: &[NodeId]) -> String {
    let mut copy = Table::default();
    copy.edit(|edit| {
        for entry in entries {
            let node = edit.doc.import(&table.doc, *entry);
            let (holder, before) = edit.slot(Place::Inside(None));
            edit.doc.insert(holder, node, before);
        }
    });
    let root = copy.doc.root();
    let holder = copy.doc.child(root, "CheatEntries").expect("the empty table has one");
    let body = copy.doc.write_one(holder);
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<CheatTable>\r\n  {body}\r\n</CheatTable>\r\n")
}
