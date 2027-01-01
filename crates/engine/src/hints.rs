//! What a value in a register or on the stack looks like, going by the memory of the program.

use crate::rows::location;
use scry_core::Memory;
use scry_core::moment::call_before;
use scry_core::process::Process;
use scry_protocol::{Address, HintKind, RegistersView, StackWord, ValueHint};
use scry_session::Session;

/// Most words of the stack that one look gives.
pub const MOST_WORDS: usize = 256;
/// Where a stack of a thread can reach from its pointer, in bytes: the usual size of one.
const STACK: u64 = 1 << 20;
/// Nothing below this is an address.
const LOWEST: u64 = 0x10000;

pub struct Hints<'a> {
    process: &'a Process,
    session: &'a Session,
    sp: u64,
}

/// `value` read as a number, if it is one that a person would take for one.
fn number(value: u64) -> Option<String> {
    // Only with the upper half empty: else it is an address, or bytes of something else.
    let low = u32::try_from(value).ok().filter(|&v| v != 0)?;
    let float = f32::from_bits(low);
    if (1e-3..=1e7).contains(&float.abs()) {
        // Three places: enough to tell a time step or a position.
        Some(format!("(float) {}", (float * 1000.0).round() / 1000.0))
    } else {
        Some(format!("(4 bytes) {}", low as i32))
    }
}

impl<'a> Hints<'a> {
    pub fn new(process: &'a Process, session: &'a Session, sp: u64) -> Self {
        Hints { process, session, sp }
    }

    pub fn words(&self, copy: &[u8]) -> Vec<StackWord> {
        let size = self.process.pointer_size();
        let word = |(i, bytes): (usize, &[u8])| {
            let mut all = [0; 8];
            all[..size].copy_from_slice(bytes);
            let value = u64::from_le_bytes(all);
            StackWord {
                offset: (i * size) as u64,
                value: format!("{value:0w$X}", w = size * 2),
                hint: self.hint(value),
            }
        };
        copy.chunks_exact(size).take(MOST_WORDS).enumerate().map(word).collect()
    }

    /// Adds the hints to the general registers of `view`, which are in the order of `values`.
    pub fn registers(&self, view: &mut RegistersView, values: &[u64]) {
        for (row, value) in view.general.iter_mut().zip(values) {
            row.hint = self.hint(*value);
        }
    }

    fn pointer(&self, at: u64) -> Option<u64> {
        let bytes = self.process.read_vec(at, self.process.pointer_size())?;
        let mut all = [0; 8];
        all[..bytes.len()].copy_from_slice(&bytes);
        Some(u64::from_le_bytes(all))
    }

    fn hint(&self, value: u64) -> Option<ValueHint> {
        let hint = |kind, text: String, address| Some(ValueHint { kind, text, address });
        let number = || number(value).and_then(|text| hint(HintKind::Number, text, None));
        if value < LOWEST {
            return number();
        }
        if let Some(place) = location(self.session, value) {
            let at = Some(Address(value));
            return if call_before(self.process, value, self.process.is_64).is_some() {
                hint(HintKind::Call, format!("called by {place}"), at)
            } else {
                hint(HintKind::Module, place, at)
            };
        }
        if (self.sp..self.sp.saturating_add(STACK)).contains(&value) {
            return hint(HintKind::Stack, format!("stack +{:X}", value - self.sp), None);
        }
        let Some(first) = self.pointer(value) else { return number() };
        let what = match location(self.session, first) {
            Some(place) => Some(place),
            // The first four bytes: what most values of a game are.
            None => self::number(first & u64::from(u32::MAX)),
        };
        let text = what.map_or_else(|| "→ memory".into(), |what| format!("→ {what}"));
        hint(HintKind::Pointer, text, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_what_they_look_like() {
        assert_eq!(number(0x3C88_8889).as_deref(), Some("(float) 0.017"));
        assert_eq!(number(10).as_deref(), Some("(4 bytes) 10"));
        assert_eq!(number(0), None);
        assert_eq!(number(1 << 40), None);
    }
}
