//! From the places that lead to the target, one row for each pointer on the way, to the ways themselves.

use super::Path;
use crate::scan::Progress;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// A place that holds a pointer.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub at: u64,
    pub value: u64,
    /// The least that the offsets from here to the target add up to.
    pub rest: u64,
}

/// How far past where a pointer leads to look: at least and at most.
pub type Reach = (u64, u64);

/// The lowest keys, however many come by.
pub struct Best<K, T> {
    items: Vec<(K, T)>,
    most: usize,
    /// The highest that was kept when there was no more room. Nothing from there on is of use.
    bound: Option<K>,
}

impl<K: Ord + Copy, T> Best<K, T> {
    pub fn new(most: usize) -> Self {
        Best { items: Vec::new(), most, bound: None }
    }

    pub fn has_room(&self, key: K) -> bool {
        self.bound.is_none_or(|bound| key < bound)
    }

    pub fn push(&mut self, key: K, item: T) {
        if self.has_room(key) {
            self.items.push((key, item));
            // Not each time one is too many: that would take far longer.
            if self.items.len() >= self.most * 2 {
                self.trim();
            }
        }
    }

    fn trim(&mut self) {
        if self.items.len() > self.most {
            self.items.select_nth_unstable_by_key(self.most - 1, |item| item.0);
            self.items.truncate(self.most);
            self.bound = self.items.last().map(|item| item.0);
        }
    }

    /// What was kept, in no order, and whether there was more.
    pub fn finish(mut self) -> (Vec<(K, T)>, bool) {
        self.trim();
        (self.items, self.bound.is_some())
    }
}

/// How many places there are for each sum of offsets, roughly. Says early which have no chance, so that threads need not
/// wait for each other to hand those in.
pub struct Counts {
    /// Those above all of them are not counted.
    parts: Vec<AtomicUsize>,
    /// How many sums share a number.
    width: u64,
}

impl Counts {
    const PARTS: u64 = 2048;

    pub fn new(reach: u64) -> Self {
        let parts = (0..Self::PARTS).map(|_| AtomicUsize::new(0)).collect();
        Counts { parts, width: (reach.saturating_mul(4) / Self::PARTS).max(1) }
    }

    /// The highest sum that may still be among the `most` lowest, for all that was added so far.
    pub fn add(&self, sums: impl Iterator<Item = u64>, most: usize) -> u64 {
        let mut any = false;
        for sum in sums {
            any = true;
            if let Some(part) = self.parts.get((sum / self.width) as usize) {
                part.fetch_add(1, Relaxed);
            }
        }
        let mut below = 0;
        let is_enough = |part: &AtomicUsize| {
            below += part.load(Relaxed);
            // One more than there is room for: so that it shows that some were left out.
            below > most
        };
        let part = if any { self.parts.iter().position(is_enough) } else { None };
        part.map_or(u64::MAX, |part| (part as u64 + 1) * self.width - 1)
    }
}

/// A row to look the least up in, for any pointer into it.
pub struct Leads<'a> {
    row: &'a [Node],
    /// A tree of the least `at` + `rest`: the row itself is the second half, and above each two is the lower one.
    least: Vec<u64>,
    pages: Pages,
}

impl<'a> Leads<'a> {
    /// The row is sorted by address.
    pub fn new(row: &'a [Node]) -> Self {
        let mut least = vec![u64::MAX; row.len()];
        least.extend(row.iter().map(|n| n.at.saturating_add(n.rest)));
        for i in (1..row.len()).rev() {
            least[i] = least[2 * i].min(least[2 * i + 1]);
        }
        Leads { row, least, pages: Pages::new(row) }
    }

    /// The least that the offsets add up to from where a pointer leads. None when that is to nothing in the row.
    pub fn rest(&self, value: u64, (least, most): Reach) -> Option<u64> {
        /// Most ends are found in these, which are read faster than the tree.
        const FEW: usize = 64;
        let nearest = value.saturating_add(least);
        let (first, end) = self.pages.around(nearest, value.saturating_add(most), self.row.len());
        if first >= end {
            return None;
        }
        let first = first + self.row[first..end].partition_point(|to| to.at < nearest);
        let mut rest = None;
        for (i, to) in self.row.iter().enumerate().skip(first) {
            let offset = to.at - value;
            // What is farther away than that can only add up to more.
            if offset > most || rest.is_some_and(|rest| offset >= rest) {
                break;
            }
            if i == first + FEW {
                let end = first + self.row[first..].partition_point(|to| to.at - value <= most);
                return rest.min(Some(self.least_of(i, end) - value));
            }
            let sum = offset.saturating_add(to.rest);
            rest = Some(rest.map_or(sum, |rest: u64| rest.min(sum)));
        }
        rest
    }

    fn least_of(&self, first: usize, end: usize) -> u64 {
        let (mut first, mut end) = (first + self.row.len(), end + self.row.len());
        let mut least = u64::MAX;
        while first < end {
            if first % 2 == 1 {
                least = least.min(self.least[first]);
                first += 1;
            }
            if end % 2 == 1 {
                end -= 1;
                least = least.min(self.least[end]);
            }
            (first, end) = (first / 2, end / 2);
        }
        least
    }
}

/// Where in a row the addresses of each page begin, as searching for that takes far longer.
struct Pages {
    /// The first 4 GB block with something in the row.
    first: u64,
    /// For each block from there on.
    blocks: Vec<Block>,
    /// For each page of the blocks that have a table: the first in the row that is there or after it.
    starts: Vec<u32>,
}

enum Block {
    /// Has nothing in it. The first after it.
    Empty(u32),
    /// Where its table begins.
    Table(usize),
}

impl Pages {
    const PAGE: u32 = 12;
    const PAGES: usize = 1 << (32 - Self::PAGE);
    /// 4 MB each. No game comes near that, but the addresses could be anywhere.
    const MOST_TABLES: usize = 32;

    fn new(row: &[Node]) -> Self {
        let block = |node: &Node| node.at >> 32;
        let mut out = Pages { first: row.first().map_or(0, block), blocks: Vec::new(), starts: Vec::new() };
        let last = row.last().map_or(0, block);
        if last - out.first > 1 << 16 || row.chunk_by(|a, b| block(a) == block(b)).nth(Self::MOST_TABLES).is_some() {
            return out;
        }
        let mut at = 0;
        for nodes in row.chunk_by(|a, b| block(a) == block(b)) {
            let empty = block(&nodes[0]) - out.first - out.blocks.len() as u64;
            out.blocks.extend((0..empty).map(|_| Block::Empty(at as u32)));
            let table = out.starts.len();
            out.blocks.push(Block::Table(table));
            for node in nodes {
                let page = (node.at as u32 >> Self::PAGE) as usize;
                // For all pages since the one before it.
                out.starts.resize(out.starts.len().max(table + page + 1), at as u32);
                at += 1;
            }
            out.starts.resize(table + Self::PAGES, at as u32);
        }
        out
    }

    /// A part of the row with all that is in this range of addresses, and little else.
    fn around(&self, first: u64, last: u64, len: usize) -> (usize, usize) {
        if self.blocks.is_empty() {
            return (0, len);
        }
        (self.start(first >> Self::PAGE, len), self.start((last >> Self::PAGE) + 1, len))
    }

    /// The first in the row on this page or after it.
    fn start(&self, page: u64, len: usize) -> usize {
        const TO_BLOCK: u32 = 32 - Pages::PAGE;
        let Some(block) = (page >> TO_BLOCK).checked_sub(self.first) else { return 0 };
        match self.blocks.get(block as usize) {
            None => len,
            Some(Block::Empty(next)) => *next as usize,
            Some(Block::Table(table)) => self.starts[table + (page as usize & (Self::PAGES - 1))] as usize,
        }
    }
}

/// Goes all ways from where they start, but none that adds up to more than the best so far.
pub struct Walk<'a> {
    /// The target, then what leads there with 1 pointer, with 2, and so on. Each sorted by address.
    pub rows: &'a [Vec<Node>],
    /// From each row to the one before it, the first of them for the one next to the target.
    pub reaches: &'a [Reach],
    /// How many offsets at the end are given.
    pub ends: usize,
    pub progress: &'a Progress,
    pub best: Best<u64, Path>,
    /// How many places it may still look at.
    pub steps: u64,
    /// Where the pointers so far lead.
    pub values: Vec<u64>,
    pub offsets: Vec<u64>,
}

impl Walk<'_> {
    /// All ways from a place with so many pointers, its own included.
    pub fn start(&mut self, node: &Node, pointers: usize) {
        self.go(node, pointers, node.at, 0);
    }

    fn go(&mut self, node: &Node, pointers: usize, base: u64, sum: u64) {
        // Twice at the same object: the same way without that round is there too, and lasts as long.
        let is_round = pointers >= self.ends && self.values.contains(&node.value);
        if is_round || self.progress.cancel.load(Relaxed) {
            return;
        }
        let (least, most) = self.reaches[pointers - 1];
        let next = &self.rows[pointers - 1];
        self.values.push(node.value);
        let first = next.partition_point(|to| to.at < node.value.saturating_add(least));
        for to in &next[first..] {
            let offset = to.at - node.value;
            let sum = sum.saturating_add(offset);
            if offset > most || !self.best.has_room(sum) {
                break;
            }
            if self.steps == 0 {
                break;
            }
            self.steps -= 1;
            if !self.best.has_room(sum.saturating_add(to.rest)) {
                continue;
            }
            self.offsets.push(offset);
            if pointers == 1 {
                self.best.push(sum, Path { base, offsets: self.offsets.clone() });
            } else {
                self.go(to, pointers - 1, base, sum);
            }
            self.offsets.pop();
        }
        self.values.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_are_kept_and_it_is_said_when_there_were_more() {
        let keep = |numbers: &[u64], most| {
            let mut best = Best::new(most);
            numbers.iter().for_each(|n| best.push(*n, *n));
            let (mut kept, had_more) = best.finish();
            kept.sort();
            (kept.into_iter().map(|item| item.1).collect::<Vec<_>>(), had_more)
        };
        assert_eq!(keep(&[5, 3, 9], 3), (vec![3, 5, 9], false));
        assert_eq!(keep(&[5, 3, 9, 4], 3), (vec![3, 4, 5], true));
        let many: Vec<u64> = (0..1000).map(|i| i * 7 % 1000).collect();
        assert_eq!(keep(&many, 10), ((0..10).collect(), true));
    }

    #[test]
    fn the_rest_is_the_least_of_all_ways() {
        let node = |at, rest| Node { at, value: 0, rest };
        let next = [node(100, 50), node(110, 10), node(130, 0), node(200, 7)];
        let leads = Leads::new(&next);
        // Past the nearest when that adds up to less, but not when it is too far.
        assert_eq!([85, 95, 105, 190].map(|value| leads.rest(value, (0, 30))), [35, 25, 15, 17].map(Some));
        assert_eq!([85, 95, 105, 201].map(|v| leads.rest(v, (25, 30))), [Some(35), None, Some(25), None]);
        // So many that they are not looked at one by one.
        let many: Vec<_> = (0..1000).map(|i| node(i, (i * 7919 % 1000) + 5000)).collect();
        let leads = Leads::new(&many);
        for (value, least, most) in [(0, 0, 999), (3, 0, 500), (100, 17, 333), (640, 1, 5000), (960, 0, 500)] {
            let sums = many.iter().filter(|n| (value + least..=value + most).contains(&n.at));
            assert_eq!(leads.rest(value, (least, most)), sums.map(|n| n.at - value + n.rest).min());
        }
    }

    #[test]
    fn what_a_row_leads_to_is_found_wherever_it_is() {
        // At the ends of pages and of 4 GB blocks, with empty ones between them.
        let mut row = Vec::new();
        for block in [1u64, 2, 5, 0x7ff6] {
            for at in [0, 8, 0xff8, 0x1000, 0x5008, 0xffff_eff8, 0xffff_fff8] {
                row.push(Node { at: (block << 32) + at, value: 0, rest: at % 7 });
            }
        }
        // And so far apart that there is no table of the pages.
        let mut wide = row.clone();
        wide.extend((0x8000..0x8040).map(|block| Node { at: block << 32, value: 0, rest: 3 }));
        for row in [row, wide] {
            let leads = Leads::new(&row);
            for near in row.iter().map(|n| n.at).chain([0, 3 << 32, 0x100 << 32, u64::MAX]) {
                for value in [0u64, 1, 0x10, 0xfff, 0x1000, 0x2000].map(|less| near.saturating_sub(less)) {
                    for (least, most) in [(0, 0), (0, 0xfff), (8, 8), (0, 0xf_ffff), (0x1000, 0x1000), (0, 7 << 32)] {
                        let range = value.saturating_add(least)..=value.saturating_add(most);
                        let sums = row.iter().filter(|n| range.contains(&n.at)).map(|n| n.at - value + n.rest);
                        assert_eq!(leads.rest(value, (least, most)), sums.min(), "{value:X} {least:X} {most:X}");
                    }
                }
            }
        }
    }

    #[test]
    fn counting_never_leaves_out_one_that_has_a_place() {
        let counts = Counts::new(0xFFF);
        let sums: Vec<u64> = (0..5000).map(|i| i * 7919 % 9973).collect();
        let bounds: Vec<u64> = sums.chunks(50).map(|part| counts.add(part.iter().copied(), 1000)).collect();
        assert_eq!(bounds[19], u64::MAX, "there is room for exactly these");
        assert!(bounds.is_sorted_by(|a, b| a >= b));
        let mut sorted = sums.clone();
        sorted.sort_unstable();
        // Not only the best, but one more, and hardly any besides.
        let last = *bounds.last().unwrap();
        assert!(last >= sorted[1000] && last < sorted[1020], "{last}");
        assert_eq!(Counts::new(0).add([5, 0, u64::MAX].into_iter(), 1), 5);
    }
}
