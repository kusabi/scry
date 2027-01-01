use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

/// A place in the memory of a target. Never a pointer of ours.
///
/// Travels as hexadecimal text: a JavaScript number cannot hold them all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "types", derive(ts_rs::TS), ts(type = "string"))]
pub struct Address(pub u64);

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("\"{0}\" is not a hexadecimal address")]
pub struct NotAnAddress(String);

impl NotAnAddress {
    pub(crate) fn new(text: &str) -> Self {
        NotAnAddress(text.into())
    }
}

impl Display for Address {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{:X}", self.0)
    }
}

impl FromStr for Address {
    type Err = NotAnAddress;

    /// As a user types it, with or without 0x.
    fn from_str(text: &str) -> Result<Self, NotAnAddress> {
        let digits = text.trim();
        let digits = digits.strip_prefix("0x").or(digits.strip_prefix("0X")).unwrap_or(digits);
        // `from_str_radix` would take a sign.
        let valid = digits.bytes().all(|b| b.is_ascii_hexdigit());
        let address = u64::from_str_radix(digits, 16).ok().filter(|_| valid);
        address.map(Address).ok_or_else(|| NotAnAddress(text.into()))
    }
}

impl Serialize for Address {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Address {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_users_type() {
        for text in ["7ff6a0", "0x7FF6A0", " 0X7ff6A0 "] {
            assert_eq!(text.parse(), Ok(Address(0x7ff6a0)));
        }
        for text in ["", "0x", "+1", "xyz", "12345678901234567"] {
            assert!(text.parse::<Address>().is_err(), "{text}");
        }
    }

    #[test]
    fn travels_as_text() {
        let last = Address(u64::MAX);
        let text = serde_json::to_string(&last).unwrap();
        assert_eq!(text, "\"FFFFFFFFFFFFFFFF\"");
        assert_eq!(serde_json::from_str::<Address>(&text).unwrap(), last);
    }
}
