//! The original's group options, which any entry can have: turning on or off what is inside along with it, and
//! giving all of it the same value.

use crate::{EntryKind, Session};
use scry_table::NodeId;

/// The attributes of an entry's `<Options>`, as the original writes them.
pub const OPTIONS: [&str; 7] = [
    "moHideChildren",
    "moActivateChildrenAsWell",
    "moDeactivateChildrenAsWell",
    "moRecursiveSetValue",
    "moAllowManualCollapseAndExpand",
    "moManualExpandCollapse",
    "moAlwaysHideChildren",
];

impl Session {
    /// Whether it is a group whose box turns it on and off, not one that only opens and closes.
    pub fn is_switch(&self, entry: NodeId) -> bool {
        let has = |name| self.table.option(entry, name);
        self.kind(entry) == EntryKind::Group
            && (self.is_active(entry) || has("moActivateChildrenAsWell") || has("moDeactivateChildrenAsWell"))
    }

    /// The entry and all that is turned with it, in the order to turn them: on, it goes before what is inside; off,
    /// after it, the last first, as that may build on what is before it. Inside, what is already so is left alone.
    pub(crate) fn with_children(&self, entry: NodeId, on: bool) -> Vec<NodeId> {
        let mut out = vec![entry];
        // Turning what is so already changes nothing inside, as tables expect.
        if self.is_active(entry) != on {
            self.add_children(entry, on, &mut out);
        }
        if !on {
            out.reverse();
        }
        out
    }

    fn add_children(&self, entry: NodeId, on: bool, out: &mut Vec<NodeId>) {
        let option = if on { "moActivateChildrenAsWell" } else { "moDeactivateChildrenAsWell" };
        if !self.table.option(entry, option) {
            return;
        }
        for child in self.table.entries(Some(entry)) {
            let has_box = matches!(self.kind(child), EntryKind::Group | EntryKind::Script | EntryKind::Value(..));
            if has_box && self.is_active(child) != on {
                out.push(child);
                self.add_children(child, on, out);
            }
        }
    }

    /// The same value for all that is inside, when the entry says so. One that cannot take it does not stop the
    /// others, as tables expect.
    pub(crate) fn set_values_inside(&mut self, entry: NodeId, text: &str) {
        if !self.table.option(entry, "moRecursiveSetValue") {
            return;
        }
        for child in self.table.entries(Some(entry)) {
            self.set_values_inside(child, text);
            let _ = self.set_value(child, text);
        }
    }
}
