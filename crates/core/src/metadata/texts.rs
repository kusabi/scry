//! The texts written in the code of a game, to find the code behind one that is seen in the game. They are those of
//! the files, so also of methods that the game has not run.

use super::{How, Metadata, User, is_library};

impl Metadata {
    /// Every use of a text that has `part` in it, whatever its capitals: the class, what of it uses the text, and the
    /// place in its `uses`. The game's own come first, then by text.
    pub fn search_texts(&self, part: &str) -> Vec<(usize, User, usize)> {
        let part = part.trim().to_lowercase();
        if part.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for (c, class) in self.classes.iter().enumerate() {
            let is_library = is_library(&self.assemblies[class.assembly]);
            let methods = class.methods.iter().enumerate().map(|(i, m)| (User::Method(i), &m.uses));
            let properties = class.properties.iter().enumerate().map(|(i, p)| (User::Property(i), &p.uses));
            for (user, uses) in methods.chain(properties) {
                for (n, used) in uses.iter().enumerate().filter(|(_, u)| u.how == How::Text) {
                    let text = used.name.to_lowercase();
                    if text.contains(&part) {
                        found.push(((is_library, text, &*class.name), (c, user, n)));
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.into_iter().map(|(_, place)| place).collect()
    }
}
