//! Memory scans.
//!
//! Memory is cut into chunks that are scanned in parallel. A chunk with few hits
//! keeps their offsets and values. One with many keeps a bit per possible place,
//! and its bytes go to a temporary file: that is how an unknown value works too.

use crate::Memory;
use crate::process::{Process, Region};
use crate::value::{Number, parse_number, parse_pattern};
use rayon::prelude::*;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Error, Result};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE};

const CHUNK: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    Exact(String),
    Bigger(String),
    Smaller(String),
    Between(String, String),
    Unknown,
    Changed,
    Unchanged,
    Increased,
    Decreased,
    IncreasedBy(String),
    DecreasedBy(String),
    /// By a percentage of the old value: from, to. With an empty `to`, what rounds to `from`.
    IncreasedByPercent(String, String),
    DecreasedByPercent(String, String),
    /// Whatever the test inside leaves out, so also a float that is no number.
    Not(Box<Test>),
}

impl Test {
    pub fn needs_previous(&self) -> bool {
        use Test::*;
        if let Not(test) = self {
            return test.needs_previous();
        }
        matches!(
            self,
            Changed
                | Unchanged
                | Increased
                | Decreased
                | IncreasedBy(_)
                | DecreasedBy(_)
                | IncreasedByPercent(..)
                | DecreasedByPercent(..)
        )
    }

    /// Whether what was typed can be looked for at all, so that a mistake is known before anything runs.
    pub fn check(&self, options: &Options) -> std::result::Result<(), String> {
        use Test::*;
        let texts = match self {
            Not(test) => return test.check(options),
            Exact(a) | Bigger(a) | Smaller(a) | IncreasedBy(a) | DecreasedBy(a) => vec![a],
            Between(a, b) => vec![a, b],
            IncreasedByPercent(from, to) | DecreasedByPercent(from, to) => return percentages(from, to).map(|_| ()),
            Unknown | Changed | Unchanged | Increased | Decreased => return Ok(()),
        };
        texts.into_iter().try_for_each(|text| match options.kind {
            Kind::Number { kind, .. } => parse_number(kind, text, options.hex).map(|_| ()),
            kind => Pattern::new(kind, text).map(|_| ()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Number { kind: Number, big_endian: bool },
    Text { wide: bool, match_case: bool },
    Bytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Need {
    Yes,
    No,
    Either,
}

impl Need {
    fn accepts(self, value: bool) -> bool {
        self == Need::Either || (self == Need::Yes) == value
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub kind: Kind,
    /// Only look at addresses divisible by this. 1, 2, 4 or 8.
    pub align: usize,
    pub hex: bool,
    pub writable: Need,
    pub executable: Need,
    pub mapped: bool,
    pub start: u64,
    pub end: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            kind: Kind::Number { kind: Number::Int, big_endian: false },
            align: 4,
            hex: false,
            writable: Need::Yes,
            executable: Need::Either,
            mapped: false,
            start: 0,
            end: u64::MAX,
        }
    }
}

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        self.done.load(Relaxed) as f32 / self.total.load(Relaxed).max(1) as f32
    }
}

/// The bytes of chunks with many hits. Windows deletes the file when it is closed.
struct Store {
    file: File,
    end: AtomicU64,
}

impl Store {
    fn new() -> Result<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let name = format!("scry-{}-{}.scan", std::process::id(), COUNT.fetch_add(1, Relaxed));
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(std::env::temp_dir().join(name))?;
        Ok(Store { file, end: AtomicU64::new(0) })
    }

    fn add(&self, bytes: &[u8]) -> Result<u64> {
        let at = self.end.fetch_add(bytes.len() as u64, Relaxed);
        let mut done = 0;
        while done < bytes.len() {
            match self.file.seek_write(&bytes[done..], at + done as u64)? {
                0 => return Err(Error::other("the scan file cannot be written")),
                n => done += n,
            }
        }
        Ok(at)
    }

    fn get(&self, at: u64, bytes: &mut [u8]) -> Result<()> {
        let mut done = 0;
        while done < bytes.len() {
            match self.file.seek_read(&mut bytes[done..], at + done as u64)? {
                0 => return Err(Error::other("the scan file is cut short")),
                n => done += n,
            }
        }
        Ok(())
    }
}

enum Hits {
    Few { offsets: Vec<u32>, values: Vec<u8> },
    Many { bits: Vec<u64>, at: u64, len: usize },
}

struct Chunk {
    base: u64,
    count: usize,
    hits: Hits,
}

/// What a scan found.
pub struct Results {
    pub options: Options,
    chunks: Vec<Chunk>,
    store: Arc<Store>,
    count: usize,
    /// Size of a hit in bytes.
    size: usize,
}

impl Results {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn value_size(&self) -> usize {
        self.size
    }

    /// Addresses with the value at the time of the scan. That is empty for text and bytes.
    pub fn get(&self, from: usize, count: usize) -> Vec<(u64, Vec<u8>)> {
        let mut out = Vec::new();
        let mut skip = from;
        for chunk in &self.chunks {
            if out.len() >= count {
                break;
            }
            if skip >= chunk.count {
                skip -= chunk.count;
                continue;
            }
            let take = count - out.len();
            match &chunk.hits {
                Hits::Few { offsets, values } => {
                    let size = values.len() / offsets.len().max(1);
                    for i in skip..offsets.len().min(skip + take) {
                        out.push((chunk.base + offsets[i] as u64, values[i * size..(i + 1) * size].to_vec()));
                    }
                }
                Hits::Many { bits, at, .. } => {
                    for slot in slots(bits).skip(skip).take(take) {
                        let offset = (slot * self.options.align) as u64;
                        let mut value = vec![0; self.size];
                        if self.store.get(at + offset, &mut value).is_err() {
                            value.clear();
                        }
                        out.push((chunk.base + offset, value));
                    }
                }
            }
            skip = 0;
        }
        out
    }
}

impl Results {
    /// The same without these addresses. The file with the values is shared.
    pub fn without(&self, addresses: &HashSet<u64>) -> Results {
        let mut gone: Vec<u64> = addresses.iter().copied().collect();
        gone.sort_unstable();
        let mut count = 0;
        let mut chunks = Vec::new();
        for (i, chunk) in self.chunks.iter().enumerate() {
            let end = self.chunks.get(i + 1).map_or(u64::MAX, |next| next.base);
            let here = &gone[gone.partition_point(|a| *a < chunk.base)..gone.partition_point(|a| *a < end)];
            let mut left = chunk.count;
            let hits = match &chunk.hits {
                Hits::Few { offsets, values } => {
                    let size = values.len() / offsets.len().max(1);
                    let (mut kept, mut kept_values) = (Vec::new(), Vec::new());
                    for (i, offset) in offsets.iter().enumerate() {
                        if here.binary_search(&(chunk.base + *offset as u64)).is_err() {
                            kept.push(*offset);
                            kept_values.extend_from_slice(&values[i * size..(i + 1) * size]);
                        }
                    }
                    left = kept.len();
                    Hits::Few { offsets: kept, values: kept_values }
                }
                Hits::Many { bits, at, len } => {
                    let mut bits = bits.clone();
                    for address in here {
                        let offset = (address - chunk.base) as usize;
                        let slot = offset / self.options.align;
                        if offset.is_multiple_of(self.options.align)
                            && let Some(word) = bits.get_mut(slot / 64)
                            && *word >> (slot % 64) & 1 != 0
                        {
                            *word &= !(1 << (slot % 64));
                            left -= 1;
                        }
                    }
                    Hits::Many { bits, at: *at, len: *len }
                }
            };
            if left > 0 {
                count += left;
                chunks.push(Chunk { base: chunk.base, count: left, hits });
            }
        }
        let options = self.options.clone();
        Results { options, chunks, store: self.store.clone(), count, size: self.size }
    }

    /// The value an address had at the time of this scan, if the address is among the hits.
    pub fn value_at(&self, address: u64) -> Option<Vec<u8>> {
        let next = self.chunks.partition_point(|c| c.base <= address);
        let chunk = &self.chunks[next.checked_sub(1)?];
        let offset = address - chunk.base;
        match &chunk.hits {
            Hits::Few { offsets, values } => {
                let i = offsets.binary_search(&u32::try_from(offset).ok()?).ok()?;
                let size = values.len() / offsets.len();
                Some(values[i * size..(i + 1) * size].to_vec())
            }
            Hits::Many { bits, at, .. } => {
                let (slot, rest) = (offset as usize / self.options.align, offset as usize % self.options.align);
                let is_hit = rest == 0 && bits.get(slot / 64)? >> (slot % 64) & 1 != 0;
                let mut value = vec![0; self.size];
                (is_hit && self.store.get(at + offset, &mut value).is_ok()).then_some(value)
            }
        }
    }
}

fn slots(bits: &[u64]) -> impl Iterator<Item = usize> + '_ {
    bits.iter().enumerate().flat_map(|(i, word)| {
        let mut word = *word;
        std::iter::from_fn(move || {
            (word != 0).then(|| {
                let bit = word.trailing_zeros() as usize;
                word &= word - 1;
                i * 64 + bit
            })
        })
    })
}

/// Readable memory that fits the options, with neighbours joined, cut into chunks.
/// Each comes with the number of bytes that may be read past its end.
fn chunks(regions: &[Region], options: &Options) -> Vec<(u64, usize, usize)> {
    let mut spans: Vec<(u64, u64)> = Vec::new();
    for r in regions {
        let fits = options.writable.accepts(r.writable) && options.executable.accepts(r.executable);
        if !fits || (r.mapped && !options.mapped) {
            continue;
        }
        let align = options.align as u64;
        let start = r.base.max(options.start).next_multiple_of(align);
        let end = (r.base + r.size).min(options.end);
        if start >= end {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => spans.push((start, end)),
        }
    }
    let mut out = Vec::new();
    for (start, end) in spans {
        let mut at = start;
        while at < end {
            let len = CHUNK.min(end - at);
            out.push((at, len as usize, (end - at - len).min(4096) as usize));
            at += len;
        }
    }
    out
}

trait Scalar: Copy + PartialOrd + Send + Sync + 'static {
    const SIZE: usize;
    fn load(bytes: &[u8]) -> Self;
    fn from_raw(raw: u64) -> Self;
    fn same(self, other: Self) -> bool;
    fn minus(self, other: Self) -> Self;
    fn to_f64(self) -> f64;
    /// The values that count as equal to `raw` as typed.
    fn around(raw: u64, text: &str) -> (Self, Self);
}

macro_rules! whole {
    ($t:ty) => {
        impl Scalar for $t {
            const SIZE: usize = size_of::<$t>();
            #[inline(always)]
            fn load(bytes: &[u8]) -> Self {
                <$t>::from_le_bytes(bytes[..size_of::<$t>()].try_into().unwrap())
            }
            fn from_raw(raw: u64) -> Self {
                raw as $t
            }
            #[inline(always)]
            fn same(self, other: Self) -> bool {
                self == other
            }
            #[inline(always)]
            fn minus(self, other: Self) -> Self {
                self.wrapping_sub(other)
            }
            fn around(raw: u64, _: &str) -> (Self, Self) {
                (raw as $t, raw as $t)
            }
            #[inline(always)]
            fn to_f64(self) -> f64 {
                self as f64
            }
        }
    };
}
whole!(i8);
whole!(i16);
whole!(i32);
whole!(i64);

macro_rules! real {
    ($t:ty, $raw:ty) => {
        impl Scalar for $t {
            const SIZE: usize = size_of::<$t>();
            #[inline(always)]
            fn load(bytes: &[u8]) -> Self {
                <$t>::from_le_bytes(bytes[..size_of::<$t>()].try_into().unwrap())
            }
            fn from_raw(raw: u64) -> Self {
                <$t>::from_bits(raw as $raw)
            }
            #[inline(always)]
            fn same(self, other: Self) -> bool {
                self.to_bits() == other.to_bits()
            }
            #[inline(always)]
            fn minus(self, other: Self) -> Self {
                self - other
            }
            /// Games show rounded numbers: 1.5 finds everything that rounds to 1.5.
            fn around(raw: u64, text: &str) -> (Self, Self) {
                let value = Self::from_raw(raw);
                if text.contains(['e', 'E']) {
                    return (value, value);
                }
                let decimals = text.trim().split(['.', ',']).nth(1).map_or(0, str::len);
                let half = 0.5 * (10.0 as $t).powi(-(decimals as i32));
                (value - half, value + half)
            }
            #[inline(always)]
            fn to_f64(self) -> f64 {
                self as f64
            }
        }
    };
}
real!(f32, u32);
real!(f64, u64);

/// The same number stored the other way round, as consoles do.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Swapped<T>(T);

impl<T: Scalar> Scalar for Swapped<T> {
    const SIZE: usize = T::SIZE;
    #[inline(always)]
    fn load(bytes: &[u8]) -> Self {
        let mut turned = [0u8; 8];
        for i in 0..T::SIZE {
            turned[i] = bytes[T::SIZE - 1 - i];
        }
        Swapped(T::load(&turned))
    }
    fn from_raw(raw: u64) -> Self {
        Swapped(T::from_raw(raw))
    }
    #[inline(always)]
    fn same(self, other: Self) -> bool {
        self.0.same(other.0)
    }
    #[inline(always)]
    fn minus(self, other: Self) -> Self {
        Swapped(self.0.minus(other.0))
    }
    fn around(raw: u64, text: &str) -> (Self, Self) {
        let (a, b) = T::around(raw, text);
        (Swapped(a), Swapped(b))
    }
    #[inline(always)]
    fn to_f64(self) -> f64 {
        self.0.to_f64()
    }
}

struct Pattern {
    bytes: Vec<(u8, u8)>,
    /// Position of the fully known byte that is searched for first.
    anchor: Option<usize>,
}

impl Pattern {
    fn new(kind: Kind, text: &str) -> std::result::Result<Self, String> {
        let bytes = match kind {
            Kind::Text { wide, match_case } => {
                let raw: Vec<u8> =
                    if wide { text.encode_utf16().flat_map(u16::to_le_bytes).collect() } else { text.into() };
                let mask = |i: usize, b: u8| {
                    let high = wide && raw[i ^ 1] != 0;
                    if match_case || high || !b.is_ascii_alphabetic() { 0xff } else { 0xdf }
                };
                raw.iter().enumerate().map(|(i, b)| (*b & mask(i, *b), mask(i, *b))).collect()
            }
            _ => parse_pattern(text)?,
        };
        if bytes.iter().all(|(_, mask)| *mask == 0) {
            return Err("there is nothing to look for".into());
        }
        // Rare bytes make a fast search; these are everywhere.
        let common = |b: u8| matches!(b, 0x00 | 0xff | 0x48 | 0x8b | 0x89 | 0xcc | 0x01 | 0x20 | 0x0f | 0x24);
        let known = |common_too: bool| bytes.iter().position(|(b, mask)| *mask == 0xff && (common_too || !common(*b)));
        let anchor = known(false).or(known(true));
        Ok(Pattern { bytes, anchor })
    }

    fn matches(&self, at: &[u8]) -> bool {
        at.len() >= self.bytes.len() && self.bytes.iter().zip(at).all(|((b, mask), have)| have & mask == *b)
    }

    /// Every hit that starts in the first `len` bytes.
    fn find(&self, bytes: &[u8], len: usize, mut hit: impl FnMut(usize)) {
        match self.anchor {
            Some(anchor) if bytes.len() > anchor => {
                for i in memchr::memchr_iter(self.bytes[anchor].0, &bytes[anchor..]) {
                    if i < len && self.matches(&bytes[i..]) {
                        hit(i);
                    }
                }
            }
            Some(_) => {}
            None => (0..len).filter(|i| self.matches(&bytes[*i..])).for_each(hit),
        }
    }
}

/// The lowest and highest percentage meant. Typed alone, a number means all that rounds to it, as for floats.
fn percentages(from: &str, to: &str) -> std::result::Result<(f64, f64), String> {
    let number = |text: &str| {
        let text = text.trim().trim_end_matches('%').trim_end().replace(',', ".");
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite());
        value.map(|v| (v, text.split('.').nth(1).map_or(0, str::len))).ok_or(format!("\"{text}\" is no percentage"))
    };
    let (from, decimals) = number(from)?;
    if to.trim().is_empty() {
        let half = 0.5 * 10f64.powi(-(decimals as i32));
        return Ok((from - half, from + half));
    }
    let (to, _) = number(to)?;
    // Room for what division leaves: 10% of 100 must not come out below 10.
    Ok((from.min(to) - 1e-9, from.max(to) + 1e-9))
}

/// How much `by` is of `old`, in percent. Nothing is a percentage of 0: that is no number, and passes no range.
fn percent_of(by: f64, old: f64) -> f64 {
    if old == 0.0 { f64::NAN } else { by / old.abs() * 100.0 }
}

struct Job<'a> {
    memory: &'a dyn Memory,
    options: &'a Options,
    progress: &'a Progress,
    previous: Option<&'a Results>,
    /// An earlier scan whose values are compared with, instead of those of `previous`.
    against: Option<&'a Results>,
    /// Keep what does not pass the test.
    not: bool,
    store: Store,
}

/// A first scan, or with `previous` a next one.
pub fn scan(
    process: &Process,
    options: &Options,
    test: &Test,
    previous: Option<&Arc<Results>>,
    progress: &Progress,
) -> std::result::Result<Results, String> {
    let regions = if previous.is_some() { Vec::new() } else { process.regions() };
    scan_memory(process, &regions, options, test, previous.map(|p| &**p), progress)
}

/// A next scan that compares with the values of `against`, such as the first scan. Addresses that are not
/// among its hits are left out.
pub fn scan_against(
    process: &Process,
    test: &Test,
    previous: &Results,
    against: &Results,
    progress: &Progress,
) -> std::result::Result<Results, String> {
    scan_memory_against(process, test, previous, against, progress)
}

pub fn scan_memory_against(
    memory: &dyn Memory,
    test: &Test,
    previous: &Results,
    against: &Results,
    progress: &Progress,
) -> std::result::Result<Results, String> {
    if !matches!(previous.options.kind, Kind::Number { .. }) || previous.options.kind != against.options.kind {
        return Err("only numbers of the same type can be compared with an earlier scan".into());
    }
    run_scan(memory, &[], &previous.options, test, Some(previous), Some(against), progress)
}

pub fn scan_memory(
    memory: &dyn Memory,
    regions: &[Region],
    options: &Options,
    test: &Test,
    previous: Option<&Results>,
    progress: &Progress,
) -> std::result::Result<Results, String> {
    run_scan(memory, regions, options, test, previous, None, progress)
}

fn run_scan(
    memory: &dyn Memory,
    regions: &[Region],
    options: &Options,
    test: &Test,
    previous: Option<&Results>,
    against: Option<&Results>,
    progress: &Progress,
) -> std::result::Result<Results, String> {
    if previous.is_none() && test.needs_previous() {
        return Err("this needs a first scan".into());
    }
    if !matches!(options.align, 1 | 2 | 4 | 8) {
        return Err("the alignment has to be 1, 2, 4 or 8".into());
    }
    let (mut test, mut not) = (test, false);
    while let Test::Not(inner) = test {
        (test, not) = (inner, !not);
    }
    if not && previous.is_none() && !matches!(options.kind, Kind::Number { .. }) {
        return Err("nearly all memory is not this: scan for something else first".into());
    }
    // A next scan looks at the same places in the same way.
    let options = &match previous {
        Some(p) => Options { hex: options.hex, ..p.options.clone() },
        None => options.clone(),
    };
    let store = Store::new().map_err(|e| format!("no temporary file: {e}"))?;
    let job = Job { memory, options, progress, previous, against, not, store };
    let work = if previous.is_none() { chunks(regions, options) } else { Vec::new() };
    let total = match previous {
        Some(p) => p.chunks.len() as u64,
        None => work.iter().map(|w| w.1 as u64).sum(),
    };
    progress.done.store(0, Relaxed);
    progress.total.store(total, Relaxed);

    let (chunks, size) = match options.kind {
        Kind::Number { kind, big_endian } => {
            let found = match (kind, big_endian) {
                (Number::Byte, _) => job.numbers::<i8>(kind, test, &work),
                (Number::Short, false) => job.numbers::<i16>(kind, test, &work),
                (Number::Int, false) => job.numbers::<i32>(kind, test, &work),
                (Number::Long, false) => job.numbers::<i64>(kind, test, &work),
                (Number::Float, false) => job.numbers::<f32>(kind, test, &work),
                (Number::Double, false) => job.numbers::<f64>(kind, test, &work),
                (Number::Short, true) => job.numbers::<Swapped<i16>>(kind, test, &work),
                (Number::Int, true) => job.numbers::<Swapped<i32>>(kind, test, &work),
                (Number::Long, true) => job.numbers::<Swapped<i64>>(kind, test, &work),
                (Number::Float, true) => job.numbers::<Swapped<f32>>(kind, test, &work),
                (Number::Double, true) => job.numbers::<Swapped<f64>>(kind, test, &work),
            };
            (found?, kind.size())
        }
        kind => {
            let Test::Exact(text) = test else { return Err("text and bytes can only be scanned exactly".into()) };
            let pattern = Pattern::new(kind, text)?;
            (job.patterns(&pattern, &work)?, pattern.bytes.len())
        }
    };
    if progress.cancel.load(Relaxed) {
        return Err("cancelled".into());
    }
    let count = chunks.iter().map(|c| c.count).sum();
    Ok(Results { options: options.clone(), chunks, store: Arc::new(job.store), count, size })
}

type Found = std::result::Result<Vec<Chunk>, String>;

impl Job<'_> {
    fn numbers<T: Scalar>(&self, kind: Number, test: &Test, work: &[(u64, usize, usize)]) -> Found {
        let raw = |text: &str| parse_number(kind, text, self.options.hex);
        let value = |text: &str| raw(text).map(T::from_raw);
        let around = |text: &str| raw(text).map(|r| T::around(r, if self.options.hex { "e" } else { text }));
        match test {
            Test::Exact(text) => {
                let (low, high) = around(text)?;
                self.run::<T, _>(work, move |new, _| (new >= low) & (new <= high))
            }
            Test::Bigger(text) => {
                let than = value(text)?;
                self.run::<T, _>(work, move |new, _| new > than)
            }
            Test::Smaller(text) => {
                let than = value(text)?;
                self.run::<T, _>(work, move |new, _| new < than)
            }
            Test::Between(a, b) => {
                let (a, b) = (value(a)?, value(b)?);
                let (low, high) = if a <= b { (a, b) } else { (b, a) };
                self.run::<T, _>(work, move |new, _| (new >= low) & (new <= high))
            }
            Test::Unknown => self.run::<T, _>(work, |_, _| true),
            Test::Changed => self.run::<T, _>(work, |new, old| !new.same(old)),
            Test::Unchanged => self.run::<T, _>(work, |new, old| new.same(old)),
            Test::Increased => self.run::<T, _>(work, |new, old| new > old),
            Test::Decreased => self.run::<T, _>(work, |new, old| new < old),
            Test::IncreasedBy(text) => {
                let (low, high) = around(text)?;
                self.run::<T, _>(work, move |new, old| {
                    let by = new.minus(old);
                    (by >= low) & (by <= high)
                })
            }
            Test::DecreasedBy(text) => {
                let (low, high) = around(text)?;
                self.run::<T, _>(work, move |new, old| {
                    let by = old.minus(new);
                    (by >= low) & (by <= high)
                })
            }
            Test::IncreasedByPercent(from, to) => {
                let (low, high) = percentages(from, to)?;
                self.run::<T, _>(work, move |new, old| {
                    let by = percent_of(new.to_f64() - old.to_f64(), old.to_f64());
                    (by >= low) & (by <= high)
                })
            }
            Test::DecreasedByPercent(from, to) => {
                let (low, high) = percentages(from, to)?;
                self.run::<T, _>(work, move |new, old| {
                    let by = percent_of(old.to_f64() - new.to_f64(), old.to_f64());
                    (by >= low) & (by <= high)
                })
            }
            Test::Not(_) => unreachable!("scan_memory takes it off"),
        }
    }

    fn run<T: Scalar, F: Fn(T, T) -> bool + Sync>(&self, work: &[(u64, usize, usize)], test: F) -> Found {
        let not = self.not;
        let test = move |new, old| test(new, old) != not;
        let Some(previous) = self.previous else {
            return self.each(work, |&(base, len, tail), buffer: &mut Vec<u8>| {
                // Values at odd addresses may reach into the next chunk.
                buffer.resize(len + tail.min(T::SIZE - 1), 0);
                let failed = self.memory.read_parts(base, buffer);
                if failed.first().is_some_and(|f| f.len() == buffer.len()) {
                    self.progress.done.fetch_add(len as u64, Relaxed);
                    return Ok(None);
                }
                let mut bits = compare::<T, _>(buffer, len, self.options.align, |new| test(new, new));
                self.forget(&mut bits, &failed, T::SIZE);
                self.progress.done.fetch_add(len as u64, Relaxed);
                self.keep::<T>(base, buffer, bits)
            });
        };
        if let Some(against) = self.against {
            return self.compared::<T, _>(previous, against, &test);
        }
        self.each(&previous.chunks, |chunk, buffer: &mut Vec<u8>| {
            self.progress.done.fetch_add(1, Relaxed);
            match &chunk.hits {
                Hits::Few { offsets, values } => self.few::<T, _>(chunk.base, offsets, values, buffer, &test),
                Hits::Many { bits, at, len } => {
                    buffer.resize(*len, 0);
                    let failed = self.memory.read_parts(chunk.base, buffer);
                    let mut old = vec![0; *len];
                    previous.store.get(*at, &mut old).map_err(|e| e.to_string())?;
                    let mut new_bits = vec![0u64; bits.len()];
                    let align = self.options.align;
                    for (w, word) in bits.iter().enumerate().filter(|(_, word)| **word != 0) {
                        let mut out = 0;
                        for bit in 0..64 {
                            let at = (w * 64 + bit) * align;
                            if word >> bit & 1 != 0 && test(T::load(&buffer[at..]), T::load(&old[at..])) {
                                out |= 1 << bit;
                            }
                        }
                        new_bits[w] = out;
                    }
                    self.forget(&mut new_bits, &failed, T::SIZE);
                    self.keep::<T>(chunk.base, buffer, new_bits)
                }
            }
        })
    }

    /// The hits of `previous`, tested against the values they had in `against`.
    fn compared<T: Scalar, F: Fn(T, T) -> bool + Sync>(
        &self,
        previous: &Results,
        against: &Results,
        test: &F,
    ) -> Found {
        self.each(&previous.chunks, |chunk, buffer: &mut Vec<u8>| {
            self.progress.done.fetch_add(1, Relaxed);
            // Next scans keep the chunks of the first where they are.
            let Ok(i) = against.chunks.binary_search_by_key(&chunk.base, |c| c.base) else { return Ok(None) };
            let then = &against.chunks[i].hits;
            // Read in one go: one read of the file for each hit would take far too long.
            let mut bytes = Vec::new();
            if let Hits::Many { at, len, .. } = then {
                bytes.resize(*len, 0);
                against.store.get(*at, &mut bytes).map_err(|e| e.to_string())?;
            }
            let old = |offset: u32| match then {
                Hits::Few { offsets, values } => {
                    let i = offsets.binary_search(&offset).ok()?;
                    Some(T::load(&values[i * T::SIZE..]))
                }
                Hits::Many { bits, .. } => {
                    let slot = offset as usize / against.options.align;
                    let is_hit = bits.get(slot / 64)? >> (slot % 64) & 1 != 0;
                    is_hit.then(|| T::load(&bytes[offset as usize..]))
                }
            };
            let passes = |offset: u32, new: &[u8]| old(offset).is_some_and(|old| test(T::load(new), old));
            match &chunk.hits {
                Hits::Few { offsets, .. } => {
                    let (mut kept, mut values) = (Vec::new(), Vec::new());
                    self.spans(chunk.base, offsets, T::SIZE, buffer, |i, new| {
                        if passes(offsets[i], new) {
                            kept.push(offsets[i]);
                            values.extend_from_slice(new);
                        }
                    });
                    let count = kept.len();
                    let hits = Hits::Few { offsets: kept, values };
                    Ok((count > 0).then_some(Chunk { base: chunk.base, count, hits }))
                }
                Hits::Many { bits, len, .. } => {
                    buffer.resize(*len, 0);
                    let failed = self.memory.read_parts(chunk.base, buffer);
                    let mut new_bits = vec![0u64; bits.len()];
                    for slot in slots(bits) {
                        let at = slot * self.options.align;
                        if passes(at as u32, &buffer[at..at + T::SIZE]) {
                            new_bits[slot / 64] |= 1 << (slot % 64);
                        }
                    }
                    self.forget(&mut new_bits, &failed, T::SIZE);
                    self.keep::<T>(chunk.base, buffer, new_bits)
                }
            }
        })
    }

    fn few<T: Scalar, F: Fn(T, T) -> bool>(
        &self,
        base: u64,
        offsets: &[u32],
        values: &[u8],
        buffer: &mut Vec<u8>,
        test: &F,
    ) -> std::result::Result<Option<Chunk>, String> {
        let (mut kept, mut new_values) = (Vec::new(), Vec::new());
        self.spans(base, offsets, T::SIZE, buffer, |i, new| {
            if test(T::load(new), T::load(&values[i * T::SIZE..])) {
                kept.push(offsets[i]);
                new_values.extend_from_slice(new);
            }
        });
        let count = kept.len();
        Ok((count > 0).then_some(Chunk { base, count, hits: Hits::Few { offsets: kept, values: new_values } }))
    }

    /// Reads scattered places, those close together in one go.
    fn spans(&self, base: u64, offsets: &[u32], size: usize, buffer: &mut Vec<u8>, mut each: impl FnMut(usize, &[u8])) {
        let mut from = 0;
        while from < offsets.len() {
            let mut to = from + 1;
            while to < offsets.len() && offsets[to] - offsets[to - 1] < 2048 {
                to += 1;
            }
            let start = offsets[from];
            buffer.resize((offsets[to - 1] - start) as usize + size, 0);
            let failed = self.memory.read_parts(base + start as u64, buffer);
            for (i, offset) in offsets.iter().enumerate().take(to).skip(from) {
                let at = (offset - start) as usize;
                if !failed.iter().any(|f| at < f.end && at + size > f.start) {
                    each(i, &buffer[at..at + size]);
                }
            }
            from = to;
        }
    }

    /// Clears the hits in memory that could not be read.
    fn forget(&self, bits: &mut [u64], failed: &[std::ops::Range<usize>], size: usize) {
        let align = self.options.align;
        for range in failed {
            let first = range.start.saturating_sub(size - 1).div_ceil(align);
            for slot in first..range.end.div_ceil(align) {
                if let Some(word) = bits.get_mut(slot / 64) {
                    *word &= !(1 << (slot % 64));
                }
            }
        }
    }

    fn keep<T: Scalar>(&self, base: u64, bytes: &[u8], bits: Vec<u64>) -> std::result::Result<Option<Chunk>, String> {
        let count: usize = bits.iter().map(|w| w.count_ones() as usize).sum();
        if count == 0 {
            return Ok(None);
        }
        // As offsets and values this would take more room than the bytes themselves.
        let hits = if count * (4 + T::SIZE) > bytes.len() / 2 {
            Hits::Many { at: self.store.add(bytes).map_err(|e| e.to_string())?, len: bytes.len(), bits }
        } else {
            let (mut offsets, mut values) = (Vec::with_capacity(count), Vec::with_capacity(count * T::SIZE));
            for slot in slots(&bits) {
                let at = slot * self.options.align;
                offsets.push(at as u32);
                values.extend_from_slice(&bytes[at..at + T::SIZE]);
            }
            Hits::Few { offsets, values }
        };
        Ok(Some(Chunk { base, count, hits }))
    }

    fn patterns(&self, pattern: &Pattern, work: &[(u64, usize, usize)]) -> Found {
        let size = pattern.bytes.len();
        let few = |base, offsets: Vec<u32>| {
            let count = offsets.len();
            (count > 0).then_some(Chunk { base, count, hits: Hits::Few { offsets, values: Vec::new() } })
        };
        if let Some(previous) = self.previous {
            return self.each(&previous.chunks, |chunk, buffer: &mut Vec<u8>| {
                self.progress.done.fetch_add(1, Relaxed);
                let Hits::Few { offsets, .. } = &chunk.hits else { return Ok(None) };
                let mut kept = Vec::new();
                self.spans(chunk.base, offsets, size, buffer, |i, bytes| {
                    if pattern.matches(bytes) != self.not {
                        kept.push(offsets[i]);
                    }
                });
                Ok(few(chunk.base, kept))
            });
        }
        self.each(work, |&(base, len, tail), buffer: &mut Vec<u8>| {
            buffer.resize(len + tail.min(size - 1), 0);
            let failed = self.memory.read_parts(base, buffer);
            let mut offsets = Vec::new();
            pattern.find(buffer, len, |at| {
                let readable = !failed.iter().any(|f| at < f.end && at + size > f.start);
                if readable && at % self.options.align == 0 {
                    offsets.push(at as u32);
                }
            });
            self.progress.done.fetch_add(len as u64, Relaxed);
            Ok(few(base, offsets))
        })
    }

    fn each<I: Sync>(
        &self,
        items: &[I],
        work: impl Fn(&I, &mut Vec<u8>) -> std::result::Result<Option<Chunk>, String> + Sync,
    ) -> Found {
        let found: std::result::Result<Vec<Option<Chunk>>, String> = items
            .par_iter()
            .map_init(Vec::new, |buffer, item| {
                if self.progress.cancel.load(Relaxed) {
                    return Err("cancelled".into());
                }
                work(item, buffer)
            })
            .collect();
        Ok(found?.into_iter().flatten().collect())
    }
}

/// One bit for each aligned place that starts in the first `len` bytes.
fn compare<T: Scalar, F: Fn(T) -> bool>(bytes: &[u8], len: usize, align: usize, test: F) -> Vec<u64> {
    if bytes.len() < T::SIZE {
        return Vec::new();
    }
    let count = len.div_ceil(align).min((bytes.len() - T::SIZE) / align + 1);
    let mut bits = vec![0u64; count.div_ceil(64)];
    if align == T::SIZE {
        // Written so that the compiler can use vector instructions.
        for (word, block) in bits.iter_mut().zip(bytes[..count * align].chunks(64 * T::SIZE)) {
            let mut hit = [0u8; 64];
            for (hit, value) in hit.iter_mut().zip(block.chunks_exact(T::SIZE)) {
                *hit = test(T::load(value)) as u8;
            }
            if hit != [0; 64] {
                *word = hit.iter().enumerate().fold(0, |w, (i, h)| w | (*h as u64) << i);
            }
        }
    } else {
        for slot in 0..count {
            let at = slot * align;
            bits[slot / 64] |= (test(T::load(&bytes[at..at + T::SIZE])) as u64) << (slot % 64);
        }
    }
    bits
}
