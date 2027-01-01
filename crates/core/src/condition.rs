//! When a breakpoint really stops: `rcx == [game.exe+10]`, `dword [rcx+800] < #100 and edx != 0`.
//!
//! Both sides are address expressions in which registers have names too, so numbers are hexadecimal; `#100` is
//! decimal. A word before a place says how to read it. Beside a float, numbers are decimal.

use crate::Memory;
use crate::address::Context;
use crate::moment::{Moment, register_name};
use crate::process::Module;
use std::cmp::Ordering;
use std::sync::Arc;

#[derive(Clone)]
pub struct Condition {
    pub text: String,
    /// One of these must hold: all its comparisons do.
    ways: Vec<Vec<Comparison>>,
    modules: Arc<Vec<Module>>,
    pointer_size: usize,
}

#[derive(Clone)]
struct Comparison {
    left: String,
    sign: &'static str,
    right: String,
}

/// Longer ones first, as `<` is the start of `<=`.
const SIGNS: [&str; 8] = ["==", "!=", "<>", "<=", ">=", "=", "<", ">"];
const KINDS: [(&str, usize, bool); 6] = [
    ("byte", 1, false),
    ("word", 2, false),
    ("dword", 4, false),
    ("qword", 8, false),
    ("float", 4, true),
    ("double", 8, true),
];

enum Value {
    /// How many bytes of it count.
    Whole(u64, usize),
    Float(f64),
}

/// Has a 0 everywhere, to try whether a condition makes sense at all.
struct Blank;

impl Memory for Blank {
    fn read(&self, _: u64, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        true
    }
}

/// The parts between any of these words.
fn split(text: &str, words: [&str; 2]) -> Vec<String> {
    let mut parts = vec![String::new()];
    for word in text.split_whitespace() {
        if words.iter().any(|w| word.eq_ignore_ascii_case(w)) {
            parts.push(String::new());
        } else if let Some(last) = parts.last_mut() {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    parts
}

fn signed(value: u64, size: usize) -> i64 {
    let shift = 64 - 8 * size.clamp(1, 8) as u32;
    ((value << shift) as i64) >> shift
}

impl Condition {
    pub fn parse(text: &str, modules: Arc<Vec<Module>>, pointer_size: usize) -> Result<Condition, String> {
        let spaced = text.replace("&&", " and ").replace("||", " or ");
        let mut ways = Vec::new();
        for way in split(&spaced, ["or", "or"]) {
            let mut all = Vec::new();
            for part in split(&way, ["and", "and"]) {
                let at = part.find(['=', '!', '<', '>']).ok_or("a comparison is missing, such as rcx == 10")?;
                let sign = SIGNS.into_iter().find(|s| part[at..].starts_with(s)).ok_or("'!' needs a '=' behind it")?;
                let (left, right) = (part[..at].trim().to_string(), part[at + sign.len()..].trim().to_string());
                all.push(Comparison { left, sign, right });
            }
            ways.push(all);
        }
        let out = Condition { text: text.trim().into(), ways, modules, pointer_size };
        for comparison in out.ways.iter().flatten() {
            out.compare(comparison, &Blank, &Moment::new(0))?;
        }
        Ok(out)
    }

    pub fn holds(&self, memory: &dyn Memory, moment: &Moment) -> Result<bool, String> {
        for way in &self.ways {
            let mut all = true;
            for comparison in way {
                all = all && self.compare(comparison, memory, moment)?;
            }
            if all {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn compare(&self, c: &Comparison, memory: &dyn Memory, moment: &Moment) -> Result<bool, String> {
        let is_float = |text: &str| matches!(self.value(text, false, memory, moment), Ok(Value::Float(_)));
        let floats = is_float(&c.left) || is_float(&c.right);
        let left = self.value(&c.left, floats, memory, moment)?;
        let right = self.value(&c.right, floats, memory, moment)?;
        let order = match (left, right) {
            (Value::Whole(a, n), Value::Whole(b, m)) => Some(signed(a, n.min(m)).cmp(&signed(b, n.min(m)))),
            (a, b) => {
                let number = |v| match v {
                    Value::Whole(v, size) => signed(v, size) as f64,
                    Value::Float(v) => v,
                };
                number(a).partial_cmp(&number(b))
            }
        };
        Ok(match c.sign {
            "=" | "==" => order == Some(Ordering::Equal),
            "!=" | "<>" => order != Some(Ordering::Equal),
            "<" => order == Some(Ordering::Less),
            ">" => order == Some(Ordering::Greater),
            "<=" => matches!(order, Some(Ordering::Less | Ordering::Equal)),
            _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
        })
    }

    fn value(&self, text: &str, floats: bool, memory: &dyn Memory, moment: &Moment) -> Result<Value, String> {
        let symbol = |name: &str| register(name, moment).map(|r| r.0).or_else(|| name.strip_prefix('#')?.parse().ok());
        let context = Context { memory, modules: &self.modules, pointer_size: self.pointer_size, symbol: &symbol };
        let first = text.split([' ', '[']).next().unwrap_or(text);
        let kind = KINDS.iter().find(|k| k.0.eq_ignore_ascii_case(first));
        let vector = |name: &str| {
            let n: usize = name.trim().to_lowercase().strip_prefix("xmm")?.parse().ok()?;
            moment.vectors.get(n).copied()
        };
        let read = |raw: &[u8], size: usize, is_float: bool| {
            let mut bytes = [0; 8];
            bytes[..size].copy_from_slice(&raw[..size]);
            match (is_float, size) {
                (true, 4) => Value::Float(f32::from_bits(u64::from_le_bytes(bytes) as u32) as f64),
                (true, _) => Value::Float(f64::from_le_bytes(bytes)),
                _ => Value::Whole(u64::from_le_bytes(bytes), size),
            }
        };
        if let Some((name, size, is_float)) = kind {
            let rest = text[name.len()..].trim();
            let rest = rest.strip_prefix("ptr").map_or(rest, str::trim);
            if let Some(raw) = vector(rest) {
                return Ok(read(&raw, *size, *is_float));
            }
            let place = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']'));
            let at =
                context.eval(place.ok_or_else(|| format!("'{name}' needs a place behind it: {name} [rcx+10]"))?)?;
            let mut raw = [0; 8];
            if !memory.read(at, &mut raw[..*size]) {
                return Err(format!("cannot read {at:X}"));
            }
            return Ok(read(&raw, *size, *is_float));
        }
        if let Some(raw) = vector(text) {
            return Ok(read(&raw, 4, true));
        }
        if floats && let Ok(number) = text.parse::<f64>() {
            return Ok(Value::Float(number));
        }
        let size = register(text, moment).map_or(self.pointer_size, |r| r.1);
        Ok(Value::Whole(context.eval(text)?, size))
    }
}

/// A register or a part of it, and how many bytes that is.
fn register(name: &str, moment: &Moment) -> Option<(u64, usize)> {
    let name = name.to_uppercase();
    if name == "RIP" || name == "EIP" {
        return Some((moment.ip, 8));
    }
    for (i, value) in moment.registers.iter().enumerate() {
        let full = register_name(i, true);
        if name == full {
            return Some((*value, 8));
        }
        let (dword, word, byte) = match i {
            8.. => (format!("{full}D"), format!("{full}W"), format!("{full}B")),
            _ => {
                let word = full[1..].to_string();
                let low = if i < 4 { format!("{}L", &word[..1]) } else { format!("{word}L") };
                (format!("E{word}"), word, low)
            }
        };
        for (part, size) in [(dword, 4), (word, 2), (byte, 1)] {
            if name == part {
                return Some((value & ((1 << (8 * size)) - 1), size));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place;

    impl Memory for Place {
        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            let mut all = [0u8; 32];
            all[..4].copy_from_slice(&(-5i32).to_le_bytes());
            all[4..8].copy_from_slice(&12.5f32.to_le_bytes());
            all[8..16].copy_from_slice(&0x1000u64.to_le_bytes());
            let at = address.wrapping_sub(0x1000) as usize;
            let Some(from) = all.get(at..).and_then(|b| b.get(..buffer.len())) else { return false };
            buffer.copy_from_slice(from);
            true
        }
    }

    #[test]
    fn compares_registers_and_memory() {
        let mut moment = Moment::new(1);
        moment.registers[1] = 0x1000;
        moment.registers[2] = 0xffff_ffff_0000_0064;
        moment.vectors[3][..4].copy_from_slice(&0.5f32.to_le_bytes());
        let holds = |text: &str| Condition::parse(text, Arc::default(), 8)?.holds(&Place, &moment);
        for yes in [
            "rcx == 1000",
            "rcx=[rcx+8]",
            "edx == #100",
            "edx == 64 and rdx != 64",
            "dl <= 64",
            "dword [rcx] == -5",
            "dword ptr [rcx] < 0",
            "dword [rcx] == FFFFFFFB",
            "float [rcx+4] == 12.5",
            "float [rcx+4] > 12 && xmm3 < 0.75",
            "rcx == 1 or rcx == 1000",
            "rcx == 1 || edx > 63 and ecx >= 1000",
        ] {
            assert_eq!(holds(yes), Ok(true), "{yes}");
        }
        for no in ["rcx == 1", "rcx == 1000 and edx == 0", "dword [rcx] > 0", "xmm3 == 0.25"] {
            assert_eq!(holds(no), Ok(false), "{no}");
        }
        for wrong in ["", "rcx", "rcx ==", "rcx ! 4", "nobody == 1", "dword rcx == 1", "[rcx == 1", "rcx == 1 and"] {
            assert!(Condition::parse(wrong, Arc::default(), 8).is_err(), "{wrong}");
        }
        assert!(holds("[5] == 1").is_err(), "cannot be read right now");
    }
}
