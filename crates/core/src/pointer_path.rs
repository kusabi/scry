//! A pointer path as one address expression, `[[game.exe+10]+a]+b`, and as a base with its offsets. The offsets are
//! in the order they are followed.

/// The base and the offsets that the brackets of an expression stand for. What is not such a chain stays in the base.
pub fn split(text: &str) -> (String, Vec<String>) {
    let mut base = text.trim();
    let mut offsets = Vec::new();
    while let Some(rest) = base.strip_prefix('[') {
        let Some(end) = closing(rest) else { break };
        let (inner, after) = (rest[..end].trim(), rest[end + 1..].trim());
        let is_offset = after.starts_with(['+', '-']) && !after.contains(['[', ']', '(', ')']);
        if inner.is_empty() || !(after.is_empty() || is_offset) {
            break;
        }
        let offset = after.strip_prefix('+').unwrap_or(after).trim();
        offsets.push(if offset.is_empty() { "0".into() } else { offset.into() });
        base = inner;
    }
    offsets.reverse();
    (base.into(), offsets)
}

/// The other way round.
pub fn join(base: &str, offsets: &[String]) -> String {
    let mut out = "[".repeat(offsets.len()) + base.trim();
    for offset in offsets {
        let offset = offset.trim();
        out += if offset.starts_with(['+', '-']) { "]" } else { "]+" };
        out += offset;
    }
    out
}

/// Where the bracket that is open before `text` closes. Those in a quoted name do not count.
fn closing(text: &str) -> Option<usize> {
    let (mut depth, mut is_quoted) = (0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => is_quoted = !is_quoted,
            '[' if !is_quoted => depth += 1,
            ']' if !is_quoted && depth == 0 => return Some(i),
            ']' if !is_quoted => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(base: &str, offsets: &[&str]) -> (String, Vec<String>) {
        (base.into(), offsets.iter().map(|o| o.to_string()).collect())
    }

    #[test]
    fn brackets_are_a_base_and_its_offsets() {
        assert_eq!(split("[[[base+10]+a]+b]"), parts("base+10", &["a", "b", "0"]));
        assert_eq!(split(" [ [\"a [1].exe\"+10] - 8 ] + 10+4 "), parts("\"a [1].exe\"+10", &["- 8", "10+4"]));
        for whole in ["game.exe+10", "[a]*2", "[a]+[b]", "10+[a]", "[[a]+4", "[]+4"] {
            assert_eq!(split(whole), parts(whole, &[]), "{whole}");
        }
    }

    #[test]
    fn a_joined_path_splits_into_what_it_was() {
        for (base, offsets) in [("game.exe+10", &["a", "-8", "0"][..]), ("[a]+[b]", &["4"]), ("+10", &[])] {
            let (base, offsets) = parts(base, offsets);
            assert_eq!(split(&join(&base, &offsets)), (base, offsets));
        }
        assert_eq!(join("base+10", &parts("", &["a", "b"]).1), "[[base+10]+a]+b");
    }
}
