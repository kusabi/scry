//! The keys that do something with an entry while playing, as the original keeps them.

use crate::table::{ENTRY_ORDER, Edit, Table};
use crate::xml::{Document, NodeId};

const ORDER: &[&str] = &["Action", "Keys", "Value", "ID", "ActivateSound", "DeactivateSound"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hotkey {
    /// Where it is in the file. None for a new one.
    pub node: Option<NodeId>,
    /// In the original's words, also those we do not know.
    pub action: String,
    /// Windows' virtual key codes, which have to be down together.
    pub keys: Vec<u16>,
    pub value: String,
    /// The name of a sound of the original's, or what its voice says.
    pub on_sound: Option<String>,
    pub off_sound: Option<String>,
}

impl Table {
    pub fn hotkeys(&self, entry: NodeId) -> Vec<Hotkey> {
        read(self.doc(), entry)
    }
}

fn read(doc: &Document, entry: NodeId) -> Vec<Hotkey> {
    let all = doc.child(entry, "Hotkeys").into_iter().flat_map(|h| doc.elements(h));
    all.filter(|h| doc.name(*h) == "Hotkey")
        .map(|node| {
            let keys = doc.child(node, "Keys").into_iter().flat_map(|k| doc.elements(k));
            Hotkey {
                node: Some(node),
                action: doc.child_text(node, "Action").unwrap_or_default().trim().into(),
                keys: keys.filter_map(|k| doc.text(k).trim().parse().ok()).collect(),
                value: doc.child_text(node, "Value").unwrap_or_default(),
                on_sound: doc.child_text(node, "ActivateSound"),
                off_sound: doc.child_text(node, "DeactivateSound"),
            }
        })
        .collect()
}

impl Edit<'_> {
    /// Those that are no longer there are removed. Of the others only what differs is written again.
    pub fn set_hotkeys(&mut self, entry: NodeId, hotkeys: &[Hotkey]) {
        let old = read(self.doc, entry);
        for gone in old.iter().filter(|o| !hotkeys.iter().any(|h| h.node == o.node)) {
            gone.node.into_iter().for_each(|node| self.doc.detach(node));
        }
        if hotkeys.is_empty() {
            return self.set(entry, "Hotkeys", None);
        }
        let holder = self.ordered_child(entry, "Hotkeys", ENTRY_ORDER);
        let ids = self.doc.elements(holder).filter_map(|h| self.doc.child_text(h, "ID")?.trim().parse::<i64>().ok());
        let mut id = ids.max().map_or(0, |id| id + 1);
        for hotkey in hotkeys {
            let before = old.iter().find(|o| hotkey.node.is_some() && o.node == hotkey.node);
            let node = before.and_then(|b| b.node).unwrap_or_else(|| {
                let node = self.doc.create("Hotkey");
                self.doc.insert(holder, node, None);
                self.set_part(node, "ID", Some(&id.to_string()));
                id += 1;
                node
            });
            if before.is_none_or(|b| b.action != hotkey.action) {
                self.set_part(node, "Action", Some(&hotkey.action));
            }
            if before.is_none_or(|b| b.keys != hotkey.keys) {
                self.set_part(node, "Keys", None);
                let keys = self.ordered_child(node, "Keys", ORDER);
                for key in &hotkey.keys {
                    let child = self.doc.create("Key");
                    self.doc.set_text(child, &key.to_string());
                    self.doc.insert(keys, child, None);
                }
            }
            if before.is_none_or(|b| b.value != hotkey.value) {
                self.set_part(node, "Value", Some(&*hotkey.value).filter(|v| !v.is_empty()));
            }
            if before.is_none_or(|b| b.on_sound != hotkey.on_sound) {
                self.set_part(node, "ActivateSound", hotkey.on_sound.as_deref());
            }
            if before.is_none_or(|b| b.off_sound != hotkey.off_sound) {
                self.set_part(node, "DeactivateSound", hotkey.off_sound.as_deref());
            }
        }
    }

    fn set_part(&mut self, hotkey: NodeId, name: &str, text: Option<&str>) {
        if let Some(text) = text {
            let node = self.ordered_child(hotkey, name, ORDER);
            self.doc.set_text(node, text);
        } else if let Some(node) = self.doc.child(hotkey, name) {
            self.doc.detach(node);
        }
    }
}
