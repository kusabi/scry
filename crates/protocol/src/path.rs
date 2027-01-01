//! A pointer path as a user writes it: `[[game.exe+1A2B]+10]+8`. The base is read, and what it
//! holds is a pointer. That plus 10 is read, and what it holds is another. That plus 8 is the
//! address. Offsets are hexadecimal, and may be negative: `[game.exe+10]-8`.

use crate::{Address, Place};

/// Most pointers one path follows.
pub const MOST_OFFSETS: usize = 16;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum BadPath {
    #[error("\"{0}\" is not a pointer path such as [[game.exe+1A2B]+10]+8")]
    Not(String),
    #[error("A path has at most {MOST_OFFSETS} offsets")]
    TooLong,
}

/// The text of a base and its offsets. A base without offsets is just the base.
pub fn path_text(base: &Place, offsets: &[i64]) -> String {
    let mut text = base.to_string();
    for &offset in offsets {
        let offset = match offset {
            0 => String::new(),
            1.. => format!("+{}", offset_text(offset)),
            _ => offset_text(offset),
        };
        text = format!("[{text}]{offset}");
    }
    text
}

/// The base as typed, and the offsets, the first one that is followed first. The base is not
/// read: it may be a name that only the engine can place.
pub fn split_path(text: &str) -> Result<(String, Vec<i64>), BadPath> {
    let not = || BadPath::Not(text.into());
    let mut rest = text.trim();
    let mut offsets = Vec::new();
    while rest.starts_with('[') {
        // The brackets of the outermost level are the first and the last.
        let close = rest.rfind(']').ok_or_else(not)?;
        let after = rest[close + 1..].trim();
        offsets.push(if after.is_empty() { 0 } else { signed_offset(after).ok_or_else(not)? });
        rest = rest[1..close].trim();
    }
    if rest.is_empty() || rest.contains(['[', ']']) {
        return Err(not());
    }
    if offsets.len() > MOST_OFFSETS {
        return Err(BadPath::TooLong);
    }
    offsets.reverse();
    Ok((rest.into(), offsets))
}

/// Hexadecimal, with a minus if it has one.
pub fn offset_text(offset: i64) -> String {
    format!("{}{:X}", if offset < 0 { "-" } else { "" }, offset.unsigned_abs())
}

/// As a user types one offset: hexadecimal, with a sign or without, `-8` or `0x10`.
pub fn parse_offset(text: &str) -> Result<i64, BadPath> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let magnitude = digits.parse::<Address>().ok().and_then(|a| i64::try_from(a.0).ok());
    magnitude.map(|m| if negative { -m } else { m }).ok_or_else(|| BadPath::Not(text.into()))
}

/// After a closing bracket an offset needs its sign: `+10` or `-8`.
fn signed_offset(text: &str) -> Option<i64> {
    text.starts_with(['+', '-']).then(|| parse_offset(text).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_paths() {
        let base: Place = "game.exe+1A2B".parse().unwrap();
        assert_eq!(path_text(&base, &[]), "game.exe+1A2B");
        let text = path_text(&base, &[0x10, 8]);
        assert_eq!(text, "[[game.exe+1A2B]+10]+8");
        assert_eq!(split_path(&text), Ok(("game.exe+1A2B".into(), vec![0x10, 8])));
        assert_eq!(path_text(&base, &[0, -8]), "[[game.exe+1A2B]]-8");
        assert_eq!(split_path("[[game.exe+1A2B]]-8").unwrap().1, vec![0, -8]);
        assert_eq!(
            split_path(" [ [ notepad++.exe + 10 ] + 0x10 ] + 8 "),
            Ok(("notepad++.exe + 10".into(), vec![0x10, 8]))
        );
        assert_eq!(split_path("1000"), Ok(("1000".into(), vec![])));
        assert_eq!(split_path("game.Run"), Ok(("game.Run".into(), vec![])));
    }

    #[test]
    fn refuses_what_is_no_path() {
        for text in ["", "[]", "[1000", "1000]", "[1000]10", "[1000]+zz", "[[1000]+1", "[a][b]"] {
            assert!(split_path(text).is_err(), "{text}");
        }
        let deep = format!("{}1000{}", "[".repeat(17), "]".repeat(17));
        assert_eq!(split_path(&deep), Err(BadPath::TooLong));
    }
}
