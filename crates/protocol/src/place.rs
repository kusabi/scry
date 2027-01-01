//! A place as a user writes it: a plain address, `module+offset`, which still holds after the
//! program has started again, or `+offset`, from what it is relative to.

use crate::{Address, NotAnAddress, offset_text, parse_offset};
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Address(Address),
    Module {
        name: String,
        offset: u64,
    },
    /// From the address of the entry that a table entry is in. Nothing else can place it.
    Relative(i64),
    /// What a file has as an address and cannot be worked out here: a symbol, or a sum. It is
    /// kept as written. Never parsed from what a user types.
    Other(String),
}

impl Display for Place {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Place::Address(address) => address.fmt(f),
            Place::Module { name, offset } => write!(f, "{name}+{offset:X}"),
            Place::Relative(offset @ 0..) => write!(f, "+{}", offset_text(*offset)),
            Place::Relative(offset) => f.write_str(&offset_text(*offset)),
            Place::Other(text) => f.write_str(text),
        }
    }
}

impl FromStr for Place {
    type Err = NotAnAddress;

    fn from_str(text: &str) -> Result<Self, NotAnAddress> {
        let text = text.trim();
        if text.starts_with(['+', '-'])
            && let Ok(offset) = parse_offset(text)
        {
            return Ok(Place::Relative(offset));
        }
        // The last one: a name may have a plus of its own, as in `notepad++.exe+10`.
        let Some((name, offset)) = text.rsplit_once('+') else {
            return text.parse().map(Place::Address);
        };
        let (name, offset) = (name.trim(), offset.trim().parse::<Address>()?);
        if name.is_empty() {
            return Err(NotAnAddress::new(text));
        }
        Ok(Place::Module { name: name.into(), offset: offset.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_and_places_in_modules() {
        assert_eq!("0x1F".parse(), Ok(Place::Address(Address(0x1f))));
        let module = |name: &str| Place::Module { name: name.into(), offset: 0x1a2b };
        assert_eq!("game.exe+1A2B".parse(), Ok(module("game.exe")));
        assert_eq!(" notepad++.exe + 0x1a2b ".parse(), Ok(module("notepad++.exe")));
        assert_eq!(module("a b.dll").to_string(), "a b.dll+1A2B");
        for (text, offset) in [("+10", 0x10), ("-8", -8), ("+0", 0)] {
            assert_eq!(text.parse(), Ok(Place::Relative(offset)), "{text}");
            assert_eq!(Place::Relative(offset).to_string(), text);
        }
        for text in ["game.exe", "+", "+zz", "game.exe+", "game.exe+zz"] {
            assert!(text.parse::<Place>().is_err(), "{text}");
        }
    }
}
