//! A type with the way it is written and kept: notation, byte order and text encoding.

use crate::{Notation, Number, ValueError, ValueType};
use serde::{Deserialize, Serialize};

/// How a value is kept in memory, beyond its type. All off is what most programs do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Style {
    /// Of integers and floats: the most significant byte comes first, as in emulated consoles.
    pub big_endian: bool,
    /// Of text: two bytes for each character, as Windows keeps it, instead of UTF-8.
    pub utf16: bool,
    /// Of what a scan looks for in text: upper and lower case are the same. Letters of English
    /// only in UTF-8, and any that has one lower case letter in UTF-16.
    pub ignore_case: bool,
}

/// A type and a way to write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub kind: ValueType,
    pub notation: Notation,
    pub style: Style,
}

impl From<ValueType> for Format {
    fn from(kind: ValueType) -> Self {
        Format { kind, notation: Notation::Signed, style: Style::default() }
    }
}

impl Format {
    fn is_swapped(&self) -> bool {
        self.style.big_endian && (self.kind.is_integer() || self.kind.is_real())
    }

    /// Of a number: its value. `bytes` must have the size of the type.
    pub fn number(&self, bytes: &[u8]) -> Number {
        match (self.is_swapped(), self.kind.size()) {
            (true, Some(size)) => {
                let little: Vec<u8> = bytes[..size].iter().rev().copied().collect();
                self.kind.number_as(self.notation, &little)
            }
            _ => self.kind.number_as(self.notation, bytes),
        }
    }

    pub fn show(&self, bytes: &[u8]) -> String {
        if self.kind == ValueType::Text && self.style.utf16 {
            let units = (bytes.as_chunks::<2>().0.iter()).map(|u| u16::from_le_bytes(*u));
            let units: Vec<u16> = units.take_while(|&u| u != 0).collect();
            return String::from_utf16_lossy(&units);
        }
        match (self.is_swapped(), self.kind.size()) {
            (true, Some(size)) => {
                let little: Vec<u8> = bytes[..size].iter().rev().copied().collect();
                self.kind.show_as(self.notation, &little)
            }
            _ => self.kind.show_as(self.notation, bytes),
        }
    }

    /// The bytes to write for what a user typed.
    pub fn parse(&self, text: &str) -> Result<Vec<u8>, ValueError> {
        if self.kind == ValueType::Text && self.style.utf16 {
            return match text {
                "" => Err(ValueError::Empty),
                _ => Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
            };
        }
        let mut bytes = self.kind.parse_as(self.notation, text)?;
        if self.is_swapped() {
            bytes.reverse();
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_order_and_encoding() {
        let big = Format {
            kind: ValueType::Int,
            notation: Notation::Signed,
            style: Style { big_endian: true, ..Style::default() },
        };
        assert_eq!(big.parse("258").unwrap(), [0, 0, 1, 2]);
        assert_eq!(big.show(&[0, 0, 1, 2]), "258");
        assert_eq!(big.number(&[0xFF; 4]), Number::Whole(-1));
        let float = Format { kind: ValueType::Float, ..big };
        assert_eq!(float.parse("1.5").unwrap(), 1.5f32.to_be_bytes());
        assert_eq!(float.show(&1.5f32.to_be_bytes()), "1.5");

        let wide = Format {
            kind: ValueType::Text,
            notation: Notation::Signed,
            style: Style { utf16: true, ..Style::default() },
        };
        assert_eq!(wide.parse("Aé").unwrap(), [0x41, 0, 0xE9, 0]);
        assert_eq!(wide.show(&[0x41, 0, 0xE9, 0, 0, 0, 0x42, 0]), "Aé");
        assert!(wide.parse("").is_err());
    }
}
