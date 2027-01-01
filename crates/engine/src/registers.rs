//! Registers as clients see them: text, in hexadecimal and read as numbers.

use scry_core::moment::{FloatRegister, Moment, long_float, register_name, to_long_float};
use scry_core::watch::INSTRUCTION;
use scry_protocol::{FlagRow, RegisterRow, RegistersView};
use scry_session::Action;

/// Bits of the flags register that have a name, and whether they can be changed.
const BITS: [(&str, u32, bool); 9] = [
    ("cf", 0, true),
    ("pf", 2, true),
    ("af", 4, true),
    ("zf", 6, true),
    ("sf", 7, true),
    ("tf", 8, false),
    ("if", 9, false),
    ("df", 10, true),
    ("of", 11, true),
];
const SEGMENTS: [&str; 6] = ["es", "cs", "ss", "ds", "fs", "gs"];

fn row(name: &str, hex: String) -> RegisterRow {
    RegisterRow { name: name.into(), hex, singles: Vec::new(), doubles: Vec::new(), hint: None }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().rev().map(|b| format!("{b:02X}")).collect()
}

/// How many general registers a program has.
pub fn count(is_64: bool) -> usize {
    if is_64 { 16 } else { 8 }
}

pub fn view(moment: &Moment, is_64: bool) -> RegistersView {
    let digits = if is_64 { 16 } else { 8 };
    let name = |i| register_name(i, is_64).to_lowercase();
    let general = (0..count(is_64)).map(|i| row(&name(i), format!("{:0digits$X}", moment.registers[i])));
    let ip = row(if is_64 { "rip" } else { "eip" }, format!("{:0digits$X}", moment.ip));
    let x87 = moment.old_floats.iter().enumerate().map(|(i, float)| {
        let bytes = float.unwrap_or_default();
        RegisterRow { doubles: vec![long_float(&bytes).to_string()], ..row(&format!("st{i}"), hex(&bytes)) }
    });
    let vector = moment.vectors.iter().take(count(is_64)).enumerate().map(|(i, bytes)| {
        let singles = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b).to_string());
        let doubles = bytes.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b).to_string());
        RegisterRow { singles: singles.collect(), doubles: doubles.collect(), ..row(&format!("xmm{i}"), hex(bytes)) }
    });
    let bit = |&(name, bit, editable): &(&str, u32, bool)| FlagRow {
        name: name.into(),
        set: moment.flags >> bit & 1 != 0,
        editable,
    };
    let segments = SEGMENTS.iter().zip(moment.segments).map(|(name, value)| row(name, format!("{value:04X}")));
    RegistersView {
        thread: moment.thread,
        general: general.chain([ip]).collect(),
        flags: row("eflags", format!("{:08X}", moment.flags)),
        bits: BITS.iter().map(bit).collect(),
        x87: x87.collect(),
        vector: vector.collect(),
        control: std::iter::once(row("mxcsr", format!("{:08X}", moment.mxcsr))).chain(segments).collect(),
    }
}

fn number(text: &str) -> Result<u64, String> {
    let digits = text.trim().trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(digits, 16).map_err(|_| format!("\"{}\" is not a hexadecimal number", text.trim()))
}

/// What a typed change of a register comes to.
pub fn change(name: &str, value: &str, is_64: bool) -> Result<Action, String> {
    let name = name.trim().to_lowercase();
    if let Some(register) = (0..count(is_64)).find(|i| register_name(*i, is_64).eq_ignore_ascii_case(&name)) {
        return Ok(Action::SetRegister { register, value: number(value)? });
    }
    let index = |prefix: &str, most: usize| {
        let at: Option<usize> = name.strip_prefix(prefix).and_then(|n| n.parse().ok());
        at.filter(|&i| i < most)
    };
    if let Some(i) = index("st", 8) {
        let float: f64 = value.trim().parse().map_err(|_| "that is not a number")?;
        let mut value = [0; 16];
        value[..10].copy_from_slice(&to_long_float(float));
        return Ok(Action::SetFloat { register: FloatRegister::St(i), value });
    }
    if let Some(i) = index("xmm", count(is_64)) {
        let digits = value.trim().trim_start_matches("0x");
        let value = u128::from_str_radix(digits, 16)
            .map_err(|_| "an xmm register takes up to 32 hexadecimal digits")?
            .to_le_bytes();
        return Ok(Action::SetFloat { register: FloatRegister::Xmm(i), value });
    }
    if let Some(&(_, bit, editable)) = BITS.iter().find(|b| b.0 == name) {
        if !editable {
            return Err(format!("the {name} flag cannot be changed"));
        }
        let on = match value.trim() {
            "1" => true,
            "0" => false,
            _ => return Err("a flag is set with 1 or 0".into()),
        };
        return Ok(Action::SetFlag { bit, on });
    }
    match name.as_str() {
        "rip" | "eip" => Ok(Action::SetRegister { register: INSTRUCTION, value: number(value)? }),
        _ => Err(format!("{name} cannot be changed")),
    }
}
