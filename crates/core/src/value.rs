//! What bytes mean, and how a value is shown and typed.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Number {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
}

impl Number {
    pub const ALL: [Number; 6] =
        [Number::Byte, Number::Short, Number::Int, Number::Long, Number::Float, Number::Double];

    pub fn size(self) -> usize {
        match self {
            Number::Byte => 1,
            Number::Short => 2,
            Number::Int | Number::Float => 4,
            Number::Long | Number::Double => 8,
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Number::Float | Number::Double)
    }

    /// The name the original uses.
    pub fn name(self) -> &'static str {
        match self {
            Number::Byte => "Byte",
            Number::Short => "2 Bytes",
            Number::Int => "4 Bytes",
            Number::Long => "8 Bytes",
            Number::Float => "Float",
            Number::Double => "Double",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ValueType {
    Number { kind: Number, big_endian: bool },
    Pointer { size: usize },
    Text { len: usize, wide: bool, stop_at_zero: bool },
    Bytes { len: usize },
    Bits { start: u8, len: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Style {
    pub signed: bool,
    pub hex: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style { signed: true, hex: false }
    }
}

impl ValueType {
    pub const fn number(kind: Number) -> Self {
        ValueType::Number { kind, big_endian: false }
    }

    /// How many bytes have to be read.
    pub fn size(self) -> usize {
        match self {
            ValueType::Number { kind, .. } => kind.size(),
            ValueType::Pointer { size } => size,
            ValueType::Text { len, wide, .. } => len * if wide { 2 } else { 1 },
            ValueType::Bytes { len } => len,
            ValueType::Bits { start, len } => (start as usize + len as usize).div_ceil(8),
        }
    }

    pub fn format(self, bytes: &[u8], style: Style) -> String {
        if bytes.len() < self.size() {
            return "??".into();
        }
        match self {
            ValueType::Number { kind, big_endian } => {
                let raw = load(&bytes[..kind.size()], big_endian);
                match kind {
                    _ if style.hex => format!("{raw:0w$X}", w = kind.size() * 2),
                    Number::Float => float(f32::from_bits(raw as u32) as f64, f32::from_bits(raw as u32)),
                    Number::Double => float(f64::from_bits(raw), f64::from_bits(raw)),
                    _ if style.signed => extend(raw, kind.size()).to_string(),
                    _ => raw.to_string(),
                }
            }
            ValueType::Pointer { size } => format!("{:X}", load(&bytes[..size], false)),
            ValueType::Text { wide, stop_at_zero, .. } => {
                let text = if wide {
                    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                    String::from_utf16_lossy(&units)
                } else {
                    match std::str::from_utf8(bytes) {
                        Ok(text) => text.into(),
                        // Cut in the middle of a letter, or an old code page.
                        Err(e) if e.error_len().is_none() => {
                            String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
                        }
                        Err(_) => bytes.iter().map(|b| *b as char).collect(),
                    }
                };
                match text.find('\0') {
                    Some(end) if stop_at_zero => text[..end].into(),
                    _ => text,
                }
            }
            ValueType::Bytes { .. } => bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "),
            ValueType::Bits { start, len } => ((wide_load(bytes) >> start) & mask(len)).to_string(),
        }
    }

    /// The bits of the bytes that belong to the value, for one that does not have all of them.
    pub fn bit_mask(self) -> Option<Vec<u8>> {
        let ValueType::Bits { start, len } = self else { return None };
        Some((mask(len) << start).to_le_bytes()[..self.size().min(16)].to_vec())
    }

    /// The bytes to write. `old` is what is there now: only bits need it, and bytes with `??` for those that stay.
    pub fn parse(self, text: &str, style: Style, old: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            ValueType::Number { kind, big_endian } => {
                let mut bytes = parse_number(kind, text, style.hex)?.to_le_bytes()[..kind.size()].to_vec();
                if big_endian {
                    bytes.reverse();
                }
                Ok(bytes)
            }
            ValueType::Pointer { size } => {
                let number = u64::from_str_radix(text.trim().trim_start_matches("0x"), 16);
                Ok(number.map_err(|_| format!("'{text}' is not an address"))?.to_le_bytes()[..size].to_vec())
            }
            ValueType::Text { wide, stop_at_zero, .. } => {
                let mut bytes: Vec<u8> = if wide {
                    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
                } else {
                    text.as_bytes().to_vec()
                };
                if stop_at_zero {
                    bytes.extend(if wide { &[0, 0][..] } else { &[0] });
                }
                Ok(bytes)
            }
            ValueType::Bytes { .. } => {
                let pattern = parse_pattern(text)?;
                let byte = |(i, (b, mask)): (usize, (u8, u8))| match (mask, old.get(i)) {
                    (0xff, _) => Ok(b),
                    (_, Some(old)) => Ok(old & !mask | b & mask),
                    (_, None) => Err("what ?? stands for cannot be read".to_string()),
                };
                pattern.into_iter().enumerate().map(byte).collect()
            }
            ValueType::Bits { start, len } => {
                let number: u128 = text.trim().parse().map_err(|_| format!("'{text}' is not a number"))?;
                if number > mask(len) {
                    return Err(format!("{number} needs more than {len} bits"));
                }
                if old.len() < self.size() {
                    return Err("the memory cannot be read".into());
                }
                let new = wide_load(old) & !(mask(len) << start) | number << start;
                Ok(new.to_le_bytes()[..old.len().min(16)].to_vec())
            }
        }
    }
}

fn mask(bits: u8) -> u128 {
    (1u128 << bits.min(127)) - 1
}

fn wide_load(bytes: &[u8]) -> u128 {
    bytes.iter().take(16).rev().fold(0, |n, b| n << 8 | *b as u128)
}

fn load(bytes: &[u8], big_endian: bool) -> u64 {
    let next = |n: u64, b: &u8| n << 8 | *b as u64;
    if big_endian { bytes.iter().fold(0, next) } else { bytes.iter().rev().fold(0, next) }
}

fn extend(raw: u64, size: usize) -> i64 {
    let shift = 64 - size * 8;
    (raw << shift) as i64 >> shift
}

fn float<T: std::fmt::Display + std::fmt::LowerExp>(size: f64, value: T) -> String {
    let size = size.abs();
    if size != 0.0 && size.is_finite() && !(1e-5..1e15).contains(&size) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// The value's bits. Whole numbers may be signed or unsigned, and hexadecimal with `0x`.
pub fn parse_number(kind: Number, text: &str, hex: bool) -> Result<u64, String> {
    let text = text.trim();
    let bad = || format!("'{text}' is not a number");
    let prefixed = text.strip_prefix("0x").or(text.strip_prefix("0X"));
    if hex || prefixed.is_some() {
        let digits = prefixed.unwrap_or(text);
        let number = u64::from_str_radix(digits, 16).map_err(|_| bad())?;
        if kind.size() < 8 && number >> (kind.size() * 8) != 0 {
            return Err(format!("{text} does not fit in {}", kind.name()));
        }
        return Ok(number);
    }
    match kind {
        Number::Float => Ok(text.replace(',', ".").parse::<f32>().map_err(|_| bad())?.to_bits() as u64),
        Number::Double => Ok(text.replace(',', ".").parse::<f64>().map_err(|_| bad())?.to_bits()),
        _ => {
            let number: i128 = text.parse().map_err(|_| bad())?;
            let bits = kind.size() * 8;
            if number < -(1i128 << (bits - 1)) || number >= 1i128 << bits {
                return Err(format!("{text} does not fit in {}", kind.name()));
            }
            Ok(number as u64 & (u64::MAX >> (64 - bits)))
        }
    }
}

/// Bytes with masks, from `48 8B ?? 4?` or `488B??4?`. A lone `?` or `*` is a whole byte.
pub fn parse_pattern(text: &str) -> Result<Vec<(u8, u8)>, String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()) {
        if word.len() == 1 {
            out.push(match word {
                "?" | "*" | "x" | "X" => (0, 0),
                _ => (u8::from_str_radix(word, 16).map_err(|_| format!("'{word}' is not a byte"))?, 0xff),
            });
            continue;
        }
        if word.len() % 2 != 0 || !word.is_ascii() {
            return Err(format!("'{word}' is not made of whole bytes"));
        }
        for pair in word.as_bytes().chunks(2) {
            let mut byte = (0u8, 0u8);
            for c in pair {
                let (digit, known) = match *c as char {
                    // Tables write a byte that may be anything in each of these ways.
                    '?' | '*' | 'x' | 'X' => (0, 0),
                    c => (c.to_digit(16).ok_or_else(|| format!("'{word}' is not a byte"))? as u8, 0xf),
                };
                byte = (byte.0 << 4 | digit, byte.1 << 4 | known);
            }
            out.push(byte);
        }
    }
    if out.is_empty() { Err("no bytes given".into()) } else { Ok(out) }
}
