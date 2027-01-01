//! The protocol's types of values, and the session's.

use scry_core::scan::{Kind, Need, Options};
use scry_core::value::{Number, Style as CoreStyle, ValueType as Core};
use scry_protocol::{Choice, Format, Notation, Scope, Style, Test, ValueType};
use scry_session::EntryChange;

/// A type as the session reads it. `length` is in bytes, for text and bytes.
pub fn to_core(format: Format, length: usize) -> Core {
    let number = |kind| Core::Number { kind, big_endian: format.style.big_endian };
    match format.kind {
        ValueType::Byte => number(Number::Byte),
        ValueType::Short => number(Number::Short),
        ValueType::Int => number(Number::Int),
        ValueType::Long => number(Number::Long),
        ValueType::Float => number(Number::Float),
        ValueType::Double => number(Number::Double),
        ValueType::Text => {
            let wide = format.style.utf16;
            Core::Text { len: if wide { length / 2 } else { length }, wide, stop_at_zero: true }
        }
        ValueType::Bytes => Core::Bytes { len: length },
        ValueType::Bits { start, length } => Core::Bits { start, len: length },
    }
}

pub fn core_style(format: Format) -> CoreStyle {
    CoreStyle { signed: format.notation == Notation::Signed, hex: format.notation == Notation::Hex }
}

fn plain(number: Number) -> ValueType {
    match number {
        Number::Byte => ValueType::Byte,
        Number::Short => ValueType::Short,
        Number::Int => ValueType::Int,
        Number::Long => ValueType::Long,
        Number::Float => ValueType::Float,
        Number::Double => ValueType::Double,
    }
}

pub fn from_core(kind: Core, style: CoreStyle) -> Format {
    let value;
    let mut look = Style::default();
    let mut notation = match style {
        CoreStyle { hex: true, .. } => Notation::Hex,
        CoreStyle { signed: false, .. } => Notation::Unsigned,
        _ => Notation::Signed,
    };
    match kind {
        Core::Number { kind, big_endian } => (value, look.big_endian) = (plain(kind), big_endian),
        Core::Pointer { size } => {
            value = if size == 4 { ValueType::Int } else { ValueType::Long };
            notation = Notation::Hex;
        }
        Core::Text { wide, .. } => (value, look.utf16) = (ValueType::Text, wide),
        Core::Bytes { .. } => value = ValueType::Bytes,
        Core::Bits { start, len } => {
            (value, notation) = (ValueType::Bits { start, length: len }, Notation::Unsigned);
        }
    }
    Format { kind: value, notation, style: look }
}

/// What a table calls the type.
pub fn type_name(kind: ValueType, big_endian: bool) -> String {
    let (name, short) = match kind {
        ValueType::Byte => return "Byte".into(),
        ValueType::Text => return "String".into(),
        ValueType::Bytes => return "Array of byte".into(),
        ValueType::Bits { .. } => return "Binary".into(),
        ValueType::Short => ("2 Bytes", "2 Byte"),
        ValueType::Int => ("4 Bytes", "4 Byte"),
        ValueType::Long => ("8 Bytes", "8 Byte"),
        ValueType::Float => ("Float", "Float"),
        ValueType::Double => ("Double", "Double"),
    };
    if big_endian { format!("{short} Big Endian") } else { name.into() }
}

/// Makes an entry be of this type. `length` is in bytes.
pub fn set_format(change: &mut EntryChange, format: Format, length: usize) {
    change.var_type = type_name(format.kind, format.style.big_endian);
    change.wide = format.kind == ValueType::Text && format.style.utf16;
    change.length = if change.wide { length / 2 } else { length };
    (change.hex, change.signed) = (format.notation == Notation::Hex, format.notation == Notation::Signed);
    if let ValueType::Bits { start, length } = format.kind {
        change.bits = (start, length, format.notation == Notation::Binary);
        change.signed = true;
    }
}

/// How an entry that is described like this looks to clients.
pub fn format_of(kind: Core, style: CoreStyle, binary: bool) -> Format {
    let mut format = from_core(kind, style);
    if binary && matches!(format.kind, ValueType::Bits { .. }) {
        format.notation = Notation::Binary;
    }
    format
}

pub fn show(bytes: &[u8], kind: Core, format: Format) -> String {
    match (kind, format.notation) {
        (Core::Bits { .. }, Notation::Binary) => format.show(bytes),
        _ => kind.format(bytes, core_style(format)),
    }
}

/// A number typed as ones and zeros, as the session takes it.
pub fn typed(text: &str, format: Format) -> Result<String, String> {
    let digits = text.trim();
    if format.notation != Notation::Binary {
        return Ok(text.into());
    }
    u64::from_str_radix(digits.trim_start_matches("0b"), 2)
        .map(|n| n.to_string())
        .map_err(|_| format!("\"{digits}\" is not made of ones and zeros"))
}

fn need(choice: Choice) -> Need {
    match choice {
        Choice::Yes => Need::Yes,
        Choice::No => Need::No,
        Choice::Either => Need::Either,
    }
}

pub fn options(format: Format, scope: Scope) -> Result<Options, String> {
    let kind = match to_core(format, 0) {
        Core::Number { kind, big_endian } => Kind::Number { kind, big_endian },
        Core::Text { wide, .. } => Kind::Text { wide, match_case: !format.style.ignore_case },
        Core::Bytes { .. } => Kind::Bytes,
        Core::Bits { .. } | Core::Pointer { .. } => return Err("a scan cannot look for single bits".into()),
    };
    let size = match kind {
        Kind::Number { kind, .. } => kind.size().min(4),
        _ => 1,
    };
    // Bytes are mostly looked for in code, which is not writable.
    let writable = match (kind, scope.writable) {
        (Kind::Bytes, Choice::Yes) => Need::Either,
        (_, choice) => need(choice),
    };
    let align = scope.align.map_or(size, usize::from);
    if !matches!(align, 1 | 2 | 4 | 8) {
        return Err("values can be looked for at every 1, 2, 4 or 8 bytes".into());
    }
    Ok(Options {
        kind,
        align,
        hex: format.notation == Notation::Hex,
        writable,
        executable: need(scope.executable),
        mapped: scope.shared,
        start: scope.from.map_or(0, |a| a.0),
        end: scope.to.map_or(u64::MAX, |a| a.0),
    })
}

/// What the results of a scan with these options are.
pub fn scanned(options: &Options, unsigned: bool) -> Format {
    let style = CoreStyle { signed: !unsigned, hex: options.hex };
    let kind = match options.kind {
        Kind::Number { kind, big_endian } => Core::Number { kind, big_endian },
        Kind::Text { wide, .. } => Core::Text { len: 0, wide, stop_at_zero: false },
        Kind::Bytes => Core::Bytes { len: 0 },
    };
    let mut format = from_core(kind, style);
    format.style.ignore_case = matches!(options.kind, Kind::Text { match_case: false, .. });
    format
}

pub fn test(test: Test) -> scry_core::scan::Test {
    use scry_core::scan::Test as To;
    match test {
        Test::Exact(a) => To::Exact(a),
        Test::Bigger(a) => To::Bigger(a),
        Test::Smaller(a) => To::Smaller(a),
        Test::Between(a, b) => To::Between(a, b),
        Test::Unknown => To::Unknown,
        Test::Changed => To::Changed,
        Test::Unchanged => To::Unchanged,
        Test::Increased => To::Increased,
        Test::Decreased => To::Decreased,
        Test::IncreasedBy(a) => To::IncreasedBy(a),
        Test::DecreasedBy(a) => To::DecreasedBy(a),
        Test::IncreasedByPercent(a, b) => To::IncreasedByPercent(a, b.unwrap_or_default()),
        Test::DecreasedByPercent(a, b) => To::DecreasedByPercent(a, b.unwrap_or_default()),
        Test::Not(inner) => To::Not(Box::new(self::test(*inner))),
    }
}
