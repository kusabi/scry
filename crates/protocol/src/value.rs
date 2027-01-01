//! Value types: reading what a user typed and showing what is in memory.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ValueType {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    Text,
    /// Bytes as they are, typed in hexadecimal. `??` stands for any byte.
    Bytes,
    /// A few bits that are next to each other: `start` is 0 to 7 in the first byte, and the
    /// `length` may reach into the bytes after it. Make one with `ValueType::bits`.
    Bits {
        start: u8,
        length: u8,
    },
}

/// How integers are typed and shown. Floats and text look the same in all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Notation {
    #[default]
    Signed,
    Unsigned,
    /// The bits as they are, so unsigned.
    Hex,
    /// Ones and zeros. Only bits are shown so: for the others it is the same as `Unsigned`.
    Binary,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ValueError {
    #[error("Enter a value")]
    Empty,
    #[error("\"{0}\" is not a valid {1} value")]
    Invalid(String, &'static str),
    #[error("\"{0}\" is not a number")]
    NotANumber(String),
    #[error("\"{0}\" is not a byte pattern. Write it like 48 8B ?? 10")]
    NotAPattern(String),
}

/// A number read from memory. Integers stay exact, floats compare as floats.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Number {
    Whole(i64),
    /// An integer in a notation without a sign. Only compared with its like.
    Unsigned(u64),
    Real(f64),
}

impl ValueType {
    /// Bits from `start` (0 to 7), `length` of them, which must fit in 8 bytes.
    pub fn bits(start: u8, length: u8) -> Option<ValueType> {
        let fits = start < 8 && length >= 1 && u16::from(start) + u16::from(length) <= 64;
        fits.then_some(ValueType::Bits { start, length })
    }

    /// Of bits: which bits of their bytes are theirs. The rest belong to the target.
    pub fn mask(self) -> Option<Vec<u8>> {
        let ValueType::Bits { start, length } = self else {
            return None;
        };
        let all = (u128::MAX >> (128 - u32::from(length))) << start;
        Some(all.to_le_bytes()[..self.size()?].to_vec())
    }

    /// Size in bytes. Text and bytes have the length of what was typed.
    pub fn size(self) -> Option<usize> {
        match self {
            ValueType::Byte => Some(1),
            ValueType::Short => Some(2),
            ValueType::Int | ValueType::Float => Some(4),
            ValueType::Long | ValueType::Double => Some(8),
            // The bytes that hold them.
            ValueType::Bits { start, length } => Some(usize::from(start + length).div_ceil(8)),
            ValueType::Text | ValueType::Bytes => None,
        }
    }

    pub fn is_integer(self) -> bool {
        matches!(self, ValueType::Byte | ValueType::Short | ValueType::Int | ValueType::Long)
    }

    pub fn is_real(self) -> bool {
        matches!(self, ValueType::Float | ValueType::Double)
    }

    /// `bytes` must have the size of the type. Not for text or bytes.
    pub fn number(self, bytes: &[u8]) -> Number {
        if let ValueType::Bits { start, length } = self {
            let mut all = [0; 8];
            let size = self.size().unwrap_or(8);
            all[..size].copy_from_slice(&bytes[..size]);
            let value = u64::from_le_bytes(all) >> start;
            return Number::Unsigned(value & (u64::MAX >> (64 - length)));
        }
        fn take<const N: usize>(bytes: &[u8]) -> [u8; N] {
            let mut taken = [0; N];
            taken.copy_from_slice(&bytes[..N]);
            taken
        }
        match self {
            ValueType::Byte => Number::Whole(i8::from_le_bytes(take(bytes)).into()),
            ValueType::Short => Number::Whole(i16::from_le_bytes(take(bytes)).into()),
            ValueType::Int => Number::Whole(i32::from_le_bytes(take(bytes)).into()),
            ValueType::Long => Number::Whole(i64::from_le_bytes(take(bytes))),
            ValueType::Float => Number::Real(f32::from_le_bytes(take(bytes)).into()),
            ValueType::Double => Number::Real(f64::from_le_bytes(take(bytes))),
            ValueType::Text | ValueType::Bytes | ValueType::Bits { .. } => {
                unreachable!("not a number")
            }
        }
    }

    /// Like `number`, but integers are unsigned unless the notation is signed.
    pub fn number_as(self, notation: Notation, bytes: &[u8]) -> Number {
        if notation == Notation::Signed || !self.is_integer() {
            return self.number(bytes);
        }
        let size = self.size().unwrap_or(8);
        let mut all = [0; 8];
        all[..size].copy_from_slice(&bytes[..size]);
        Number::Unsigned(u64::from_le_bytes(all))
    }

    pub fn show_as(self, notation: Notation, bytes: &[u8]) -> String {
        if let ValueType::Bits { length, .. } = self
            && let Number::Unsigned(n) = self.number(bytes)
        {
            return match notation {
                Notation::Binary => format!("{n:0width$b}", width = usize::from(length)),
                Notation::Hex => format!("{n:X}"),
                _ => n.to_string(),
            };
        }
        if notation == Notation::Signed || !self.is_integer() {
            return self.show(bytes);
        }
        match self.number_as(notation, bytes) {
            Number::Unsigned(n) if notation == Notation::Hex => format!("{n:X}"),
            Number::Unsigned(n) => n.to_string(),
            Number::Whole(n) => n.to_string(),
            Number::Real(n) => n.to_string(),
        }
    }

    pub fn show(self, bytes: &[u8]) -> String {
        match self {
            ValueType::Text => {
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                String::from_utf8_lossy(&bytes[..end]).into_owned()
            }
            ValueType::Bytes => {
                let pairs: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                pairs.join(" ")
            }
            _ => match self.number(bytes) {
                Number::Whole(n) => n.to_string(),
                Number::Unsigned(n) => n.to_string(),
                // With the digits of its own size: 0.1, and not 0.10000000149011612.
                Number::Real(n) if self == ValueType::Float => (n as f32).to_string(),
                Number::Real(n) => n.to_string(),
            },
        }
    }

    /// The bytes to write for what a user typed. Integers may be given signed or unsigned.
    pub fn parse(self, text: &str) -> Result<Vec<u8>, ValueError> {
        self.parse_as(Notation::Signed, text)
    }

    /// `parse`, with integers read as hexadecimal digits in that notation, with or without 0x.
    pub fn parse_as(self, notation: Notation, text: &str) -> Result<Vec<u8>, ValueError> {
        if self == ValueType::Text {
            return match text {
                "" => Err(ValueError::Empty),
                _ => Ok(text.as_bytes().to_vec()),
            };
        }
        if self == ValueType::Bytes {
            let all: Option<Vec<u8>> = pattern(text)?.into_iter().collect();
            return all.ok_or_else(|| ValueError::Invalid(text.into(), self.name()));
        }
        let text = text.trim();
        let bad = || ValueError::Invalid(text.into(), self.name());
        if let ValueType::Bits { start, length } = self {
            // Only their own bits are set. The caller must not write the others.
            let (radix, digits) = match notation {
                Notation::Binary => (2, text.strip_prefix("0b").unwrap_or(text)),
                Notation::Hex => (16, text.strip_prefix("0x").unwrap_or(text)),
                _ => (10, text),
            };
            let clean = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
            let n = u64::from_str_radix(digits, radix).ok().filter(|_| clean);
            let n = n.filter(|n| *n <= u64::MAX >> (64 - length));
            let n = n.ok_or_else(bad)?;
            let size = self.size().unwrap_or(8);
            return Ok((u128::from(n) << start).to_le_bytes()[..size].to_vec());
        }
        match self {
            ValueType::Float => Ok((real(text).ok_or_else(bad)? as f32).to_le_bytes().to_vec()),
            ValueType::Double => Ok(real(text).ok_or_else(bad)?.to_le_bytes().to_vec()),
            _ => {
                let size = self.size().unwrap_or(8);
                let n: i128 = match notation {
                    Notation::Hex => {
                        let digits = text.strip_prefix("0x").or(text.strip_prefix("0X"));
                        let digits = digits.unwrap_or(text);
                        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                            return Err(bad());
                        }
                        i128::from(u64::from_str_radix(digits, 16).map_err(|_| bad())?)
                    }
                    _ => text.parse().map_err(|_| bad())?,
                };
                let bits = size as u32 * 8;
                if n < -(1i128 << (bits - 1)) || n >= (1i128 << bits) {
                    return Err(bad());
                }
                Ok(n.to_le_bytes()[..size].to_vec())
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            ValueType::Byte => "byte",
            ValueType::Short => "2 byte",
            ValueType::Int => "4 byte",
            ValueType::Long => "8 byte",
            ValueType::Float => "float",
            ValueType::Double => "double",
            ValueType::Text => "text",
            ValueType::Bytes => "byte pattern",
            ValueType::Bits { .. } => "bits",
        }
    }
}

/// The bytes of a pattern such as `48 8B ?? 10`, None for any byte. Spaces may be left out.
pub fn pattern(text: &str) -> Result<Vec<Option<u8>>, ValueError> {
    let bad = || ValueError::NotAPattern(text.into());
    let mut bytes = Vec::new();
    for word in text.split_whitespace() {
        if word == "?" {
            bytes.push(None);
            continue;
        }
        if !word.is_ascii() || word.len() % 2 != 0 {
            return Err(bad());
        }
        for pair in word.as_bytes().chunks(2) {
            bytes.push(match pair {
                b"??" => None,
                _ => {
                    let digit = |d: u8| char::from(d).to_digit(16).ok_or_else(bad);
                    Some((digit(pair[0])? * 16 + digit(pair[1])?) as u8)
                }
            });
        }
    }
    if bytes.is_empty() {
        return Err(ValueError::Empty);
    }
    Ok(bytes)
}

/// A finite number, with a comma or a point.
pub fn real(text: &str) -> Option<f64> {
    let n: f64 = text.trim().replace(',', ".").parse().ok()?;
    n.is_finite().then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_take_signed_and_unsigned() {
        assert_eq!(ValueType::Byte.parse("255").unwrap(), [255]);
        assert_eq!(ValueType::Byte.parse("-1").unwrap(), [255]);
        assert!(ValueType::Byte.parse("256").is_err());
        assert!(ValueType::Byte.parse("-129").is_err());
        assert_eq!(ValueType::Int.show(&ValueType::Int.parse("-5").unwrap()), "-5");
    }

    #[test]
    fn notations() {
        let byte = ValueType::Byte;
        assert_eq!(byte.show(&[200]), "-56");
        assert_eq!(byte.show_as(Notation::Unsigned, &[200]), "200");
        assert_eq!(byte.show_as(Notation::Hex, &[200]), "C8");
        assert_eq!(byte.parse_as(Notation::Hex, "c8").unwrap(), [200]);
        assert_eq!(byte.parse_as(Notation::Hex, " 0xC8 ").unwrap(), [200]);
        for wrong in ["100", "-1", "+1", "g", "0x", ""] {
            assert!(byte.parse_as(Notation::Hex, wrong).is_err(), "{wrong}");
        }
        let long = ValueType::Long;
        let all = [0xFF; 8];
        assert_eq!(long.show_as(Notation::Unsigned, &all), u64::MAX.to_string());
        assert_eq!(long.parse_as(Notation::Hex, "FFFFFFFFFFFFFFFF").unwrap(), all);
        // Floats look the same.
        let float = ValueType::Float.parse("1.5").unwrap();
        assert_eq!(ValueType::Float.show_as(Notation::Hex, &float), "1.5");
    }

    #[test]
    fn patterns() {
        let wanted = [Some(0x48), Some(0x8B), None, Some(0x10)];
        for text in ["48 8B ?? 10", " 488b??10 ", "48 8b ? 10"] {
            assert_eq!(pattern(text).unwrap(), wanted, "{text}");
        }
        for wrong in ["4", "48 8", "4G", "?8", "+1", "??? "] {
            assert!(pattern(wrong).is_err(), "{wrong}");
        }
        assert_eq!(pattern("  "), Err(ValueError::Empty));
        assert!(ValueType::Bytes.parse("48 ??").is_err());
        assert_eq!(ValueType::Bytes.show(&[0x48, 0x0B]), "48 0B");
    }

    #[test]
    fn bits() {
        let bits = ValueType::bits(3, 2).unwrap();
        assert_eq!(bits.size(), Some(1));
        assert_eq!(bits.mask().unwrap(), [0b0001_1000]);
        // The neighbours are not part of it.
        assert_eq!(bits.show(&[0b1110_1111]), "1");
        assert_eq!(bits.show_as(Notation::Binary, &[0b1110_1111]), "01");
        assert_eq!(bits.parse("3").unwrap(), [0b0001_1000]);
        assert_eq!(bits.parse_as(Notation::Binary, "10").unwrap(), [0b0001_0000]);
        assert_eq!(bits.parse_as(Notation::Hex, "0x1").unwrap(), [0b0000_1000]);
        for wrong in ["4", "-1", "", "x"] {
            assert!(bits.parse(wrong).is_err(), "{wrong}");
        }
        assert!(bits.parse_as(Notation::Binary, "2").is_err());
        // Into the next byte.
        let wide = ValueType::bits(6, 4).unwrap();
        assert_eq!(wide.size(), Some(2));
        assert_eq!(wide.mask().unwrap(), [0xC0, 0x03]);
        assert_eq!(wide.parse("15").unwrap(), [0xC0, 0x03]);
        assert_eq!(wide.show(&[0xC0, 0x02]), "11");
        assert!(ValueType::bits(8, 1).is_none() && ValueType::bits(0, 0).is_none());
        assert!(ValueType::bits(7, 58).is_none() && ValueType::bits(7, 57).is_some());
    }

    #[test]
    fn floats_show_as_typed() {
        assert_eq!(ValueType::Float.show(&ValueType::Float.parse("0,1").unwrap()), "0.1");
        assert!(ValueType::Float.parse("nan").is_err());
    }
}
