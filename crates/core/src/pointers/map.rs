//! The pointers of a game, read once: going through them takes far less time than reading all memory again.

use crate::Memory;
use crate::process::Region;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Memory is read in pieces of this size.
const PIECE: u64 = 1 << 20;
/// Of a value in 64 bit. No address needs more.
const BYTES: usize = 6;
/// However much is free: enough for some 300 million pointers.
const MOST_ROOM: u64 = 2 << 30;

/// Room for a map without getting in the way of the game: a quarter of what is free now.
pub fn free_room() -> u64 {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        0 => 0,
        _ => (status.ullAvailPhys.min(status.ullAvailPageFile) / 4).min(MOST_ROOM),
    }
}

/// All writable memory, piece by piece.
pub struct Map<'a> {
    memory: &'a dyn Memory,
    pointer_size: usize,
    pieces: Vec<Piece>,
    targets: Targets,
    room: u64,
    used: AtomicU64,
    is_full: AtomicBool,
}

struct Piece {
    base: u64,
    len: usize,
    /// None in there: it did not fit. It is read again each time.
    pointers: OnceLock<Option<Pointers>>,
}

/// What can be a pointer in a piece, in order.
struct Pointers {
    /// Where they are: which 64 places, and a bit for each of those.
    blocks: Box<[(u16, u64)]>,
    values: Box<[u8]>,
}

/// What each thread needs to go through pieces.
#[derive(Default)]
pub struct Scratch {
    bytes: Vec<u8>,
    blocks: Vec<(u16, u64)>,
    values: Vec<u8>,
}

impl<'a> Map<'a> {
    /// `reach`: the farthest that anything looked for can be past where a pointer leads. Nothing is read yet.
    pub fn new(
        memory: &'a dyn Memory,
        regions: &[Region],
        pointer_size: usize,
        target: u64,
        reach: u64,
        room: u64,
    ) -> Self {
        let mut pieces = Vec::new();
        for r in regions.iter().filter(|r| r.writable) {
            for at in (0..r.size).step_by(PIECE as usize) {
                let len = PIECE.min(r.size - at) as usize;
                pieces.push(Piece { base: r.base + at, len, pointers: OnceLock::new() });
            }
        }
        let parts = regions.iter().filter(|r| r.writable && r.size > 0).map(|r| (r.base, r.base + (r.size - 1)));
        let targets = Targets::new(parts.chain([(target, target)]), reach);
        // Such addresses do not exist, but then none may be left out.
        let room = if targets.last >> (8 * BYTES) == 0 { room } else { 0 };
        Map { memory, pointer_size, pieces, targets, room, used: AtomicU64::new(0), is_full: AtomicBool::new(false) }
    }

    /// The number of pieces.
    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    /// Where a piece begins and ends.
    pub fn range(&self, piece: usize) -> std::ops::Range<u64> {
        let piece = &self.pieces[piece];
        piece.base..piece.base + piece.len as u64
    }

    /// Whether some of it did not fit.
    pub fn is_full(&self) -> bool {
        self.is_full.load(Relaxed)
    }

    /// Each place in a piece and its value, at least all those that lead near memory or the target.
    pub fn each(&self, piece: usize, scratch: &mut Scratch, mut each: impl FnMut(u64, u64)) {
        let Piece { base, len, pointers } = &self.pieces[piece];
        let mut was_read = false;
        let pointers = pointers.get_or_init(|| {
            was_read = true;
            self.read(*base, *len, scratch);
            self.keep(scratch)
        });
        if let Some(pointers) = pointers {
            return match self.pointer_size {
                8 => pointers.each::<8, BYTES>(*base, each),
                _ => pointers.each::<4, 4>(*base, each),
            };
        }
        if !was_read {
            self.read(*base, *len, scratch);
        }
        words(&scratch.bytes, self.pointer_size, |i, value| each(base + (i * self.pointer_size) as u64, value));
    }

    fn read(&self, base: u64, len: usize, scratch: &mut Scratch) {
        scratch.bytes.resize(len, 0);
        self.memory.read_parts(base, &mut scratch.bytes);
    }

    /// Puts what was read in the map, when there is room.
    fn keep(&self, scratch: &mut Scratch) -> Option<Pointers> {
        if self.used.load(Relaxed) >= self.room {
            self.is_full.store(true, Relaxed);
            return None;
        }
        let Scratch { bytes, blocks, values } = scratch;
        blocks.clear();
        values.clear();
        let size = if self.pointer_size == 8 { BYTES } else { 4 };
        words(bytes, self.pointer_size, |i, value| {
            if self.targets.may_have(value) {
                let block = (i / 64) as u16;
                match blocks.last_mut() {
                    Some(last) if last.0 == block => last.1 |= 1 << (i % 64),
                    _ => blocks.push((block, 1 << (i % 64))),
                }
                values.extend_from_slice(&value.to_le_bytes()[..size]);
            }
        });
        let takes = (size_of_val(&blocks[..]) + values.len()) as u64;
        if self.used.fetch_add(takes, Relaxed) + takes > self.room {
            self.is_full.store(true, Relaxed);
            return None;
        }
        Some(Pointers { blocks: blocks.as_slice().into(), values: values.as_slice().into() })
    }
}

impl Pointers {
    /// `SIZE` is that of a pointer, `KEPT` how many bytes of it are here.
    fn each<const SIZE: u64, const KEPT: usize>(&self, base: u64, mut each: impl FnMut(u64, u64)) {
        let (values, _) = self.values.as_chunks::<KEPT>();
        let mut values = values.iter();
        for (block, bits) in &self.blocks {
            let mut bits = *bits;
            while bits != 0 {
                let i = u64::from(*block) * 64 + u64::from(bits.trailing_zeros());
                bits &= bits - 1;
                let Some(value) = values.next() else { return };
                let mut whole = [0; 8];
                whole[..KEPT].copy_from_slice(value);
                each(base + i * SIZE, u64::from_le_bytes(whole));
            }
        }
    }
}

fn words(bytes: &[u8], pointer_size: usize, mut each: impl FnMut(usize, u64)) {
    match pointer_size {
        8 => bytes.as_chunks().0.iter().enumerate().for_each(|(i, raw)| each(i, u64::from_le_bytes(*raw))),
        _ => bytes.as_chunks().0.iter().enumerate().for_each(|(i, raw)| each(i, u32::from_le_bytes(*raw).into())),
    }
}

/// Where a pointer has to lead to be of use, roughly: a bit for each megabyte.
struct Targets {
    first: u64,
    last: u64,
    bits: Vec<u64>,
}

impl Targets {
    const SHIFT: u32 = 20;

    /// `parts`: first and last address of each.
    fn new(parts: impl Iterator<Item = (u64, u64)>, reach: u64) -> Self {
        let mut parts: Vec<_> = parts.map(|(first, last)| (first.saturating_sub(reach), last)).collect();
        parts.sort_unstable();
        let first = parts.first().map_or(0, |part| part.0);
        let last = parts.iter().map(|part| part.1).max().unwrap_or(0);
        let mut out = Targets { first, last, bits: Vec::new() };
        if last >> (8 * BYTES) == 0 {
            // Only what is used of it takes memory.
            out.bits = vec![0; ((last - first) >> Self::SHIFT) as usize / 64 + 1];
            // With a large reach they lie over each other: no bit twice.
            let mut next = 0;
            for (from, to) in parts {
                let end = ((to - first) >> Self::SHIFT) + 1;
                (next.max((from - first) >> Self::SHIFT)..end).for_each(|i| out.bits[i as usize / 64] |= 1 << (i % 64));
                next = next.max(end);
            }
        }
        out
    }

    fn may_have(&self, value: u64) -> bool {
        let i = value.wrapping_sub(self.first);
        i <= self.last - self.first && {
            let i = i >> Self::SHIFT;
            self.bits[(i / 64) as usize] >> (i % 64) & 1 != 0
        }
    }
}
