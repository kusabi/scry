//! The paths from an object to a value: `+30 → +18 → +4` means `[[object+30]+18]+4` holds it.

use crate::Memory;
use std::collections::HashSet;

/// How many paths are kept, and how many objects are looked into, at most.
pub const MOST_PATHS: usize = 500;
const MOST_OBJECTS: usize = 20_000;

/// Which offsets, from the object on, lead to the value. All but the last are pointers.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Path {
    pub offsets: Vec<i64>,
}

impl Path {
    /// The way as an address that the original reads too: `[[base+30]+18]+4`.
    pub fn way(&self, base: &str) -> String {
        let Some((last, pointers)) = self.offsets.split_last() else { return base.into() };
        let add = |way: String, offset: &i64| match offset {
            o if *o < 0 => format!("{way}-{:X}", o.unsigned_abs()),
            o => format!("{way}+{o:X}"),
        };
        let inner = pointers.iter().fold(base.to_string(), |way, o| format!("[{}]", add(way, o)));
        add(inner, last)
    }

    pub fn text(&self) -> String {
        let one = |o: &i64| if *o < 0 { format!("-{:X}", o.unsigned_abs()) } else { format!("+{o:X}") };
        self.offsets.iter().map(one).collect::<Vec<_>>().join(" → ")
    }
}

fn pointer(memory: &dyn Memory, at: u64, size: usize) -> Option<u64> {
    let mut bytes = memory.read_vec(at, size)?;
    bytes.resize(8, 0);
    Some(u64::from_le_bytes(bytes.try_into().ok()?)).filter(|to| *to > 0xFFFF)
}

/// Where a path ends, if every pointer on it can be read.
pub fn follow(memory: &dyn Memory, base: u64, pointer_size: usize, path: &Path) -> Option<u64> {
    let (last, pointers) = path.offsets.split_last()?;
    let mut at = base;
    for offset in pointers {
        at = pointer(memory, at.checked_add_signed(*offset)?, pointer_size)?;
    }
    at.checked_add_signed(*last)
}

/// Whether the bytes at the end of a path are `value`.
pub fn holds(memory: &dyn Memory, base: u64, pointer_size: usize, path: &Path, value: &[u8]) -> bool {
    follow(memory, base, pointer_size, path)
        .and_then(|at| memory.read_vec(at, value.len()))
        .is_some_and(|bytes| bytes == value)
}

/// Looks `span` bytes into the object and into what it points to, `levels` deep. The shortest paths come first.
pub fn find(
    memory: &dyn Memory,
    base: u64,
    pointer_size: usize,
    value: &[u8],
    span: usize,
    levels: usize,
) -> Vec<Path> {
    let step = value.len().clamp(1, 4);
    let mut found = Vec::new();
    let mut seen: HashSet<u64> = HashSet::from([base]);
    let mut now = vec![(base, Vec::<i64>::new())];
    for level in 0..levels.max(1) {
        let mut next = Vec::new();
        for (at, way) in &now {
            let mut bytes = vec![0; span];
            memory.read_parts(*at, &mut bytes);
            let mut offset = 0;
            while offset + value.len() <= span {
                if bytes[offset..offset + value.len()] == *value {
                    let mut offsets = way.clone();
                    offsets.push(offset as i64);
                    found.push(Path { offsets });
                    if found.len() >= MOST_PATHS {
                        return found;
                    }
                }
                offset += step;
            }
            if level + 1 == levels.max(1) {
                continue;
            }
            for offset in (0..=span.saturating_sub(pointer_size)).step_by(pointer_size) {
                let mut raw = bytes[offset..offset + pointer_size].to_vec();
                raw.resize(8, 0);
                let to = u64::from_le_bytes(raw.try_into().unwrap_or_default());
                if to > 0xFFFF && seen.len() < MOST_OBJECTS && memory.read_vec(to, 1).is_some() && seen.insert(to) {
                    let mut offsets = way.clone();
                    offsets.push(offset as i64);
                    next.push((to, offsets));
                }
            }
        }
        now = next;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Buffer(Vec<u8>);

    impl Memory for Buffer {
        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            let start = address as usize;
            match self.0.get(start..start + buffer.len()) {
                Some(bytes) => {
                    buffer.copy_from_slice(bytes);
                    true
                }
                None => false,
            }
        }
    }

    #[test]
    fn a_value_is_found_through_pointers() {
        let mut memory = vec![0u8; 0x20000];
        // The object at 0x10000 points at 0x11000 from +30; there +18 points at 0x12000, which holds 1234 at +4.
        memory[0x10030..0x10038].copy_from_slice(&0x11000u64.to_le_bytes());
        memory[0x11018..0x11020].copy_from_slice(&0x12000u64.to_le_bytes());
        memory[0x12004..0x12008].copy_from_slice(&1234u32.to_le_bytes());
        let memory = Buffer(memory);
        let value = 1234u32.to_le_bytes();
        let found = find(&memory, 0x10000, 8, &value, 0x200, 3);
        assert_eq!(found, vec![Path { offsets: vec![0x30, 0x18, 4] }]);
        assert_eq!(found[0].text(), "+30 → +18 → +4");
        assert_eq!(found[0].way("player"), "[[player+30]+18]+4");
        assert!(holds(&memory, 0x10000, 8, &found[0], &value));
        assert!(!holds(&memory, 0x10000, 8, &found[0], &1235u32.to_le_bytes()));
        assert!(find(&memory, 0x10000, 8, &value, 0x200, 2).is_empty());
    }
}
