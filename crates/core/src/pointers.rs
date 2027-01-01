//! Finds ways to an address that stay the same in every run: from a fixed place in a module,
//! through pointers.

use crate::Memory;
use crate::process::{Module, Region};
use crate::scan::Progress;
use map::{Map, Scratch};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use walk::{Best, Counts, Leads, Node, Reach, Walk};

mod map;
mod walk;

/// Read the pointer at `base`, add the first offset, read the pointer there, and so on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub base: u64,
    pub offsets: Vec<u64>,
}

/// Where to search, and how far.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// The most pointers on the way, up to [`MOST_DEPTH`].
    pub depth: usize,
    /// How far past where a pointer leads to look, up to [`MOST_REACH`]: the size of a big object.
    pub reach: u64,
    pub starts: Starts,
    /// What every way has to end with, the offset next to the target last. These may be larger than `reach`.
    pub ends: Vec<u64>,
}

/// The modules a way may start in. Through the others it can still lead.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Starts {
    Any,
    NotWindows,
    /// Their names.
    Only(Vec<String>),
}

impl Default for Settings {
    fn default() -> Self {
        Settings { depth: 5, reach: 0xFFF, starts: Starts::Any, ends: Vec::new() }
    }
}

impl Settings {
    /// The error says what cannot be searched for.
    pub fn check(&self) -> Result<(), String> {
        if !(1..=MOST_DEPTH).contains(&self.depth) {
            return Err(format!("a way can have 1 to {MOST_DEPTH} pointers"));
        }
        if self.reach > MOST_REACH {
            return Err(format!("the largest offset can be up to {MOST_REACH:X}"));
        }
        if self.ends.len() > self.depth {
            return Err(format!("{} last offsets need as many pointers on the way", self.ends.len()));
        }
        Ok(())
    }
}

impl Starts {
    pub fn allows(&self, module: &Module) -> bool {
        match self {
            Starts::Any => true,
            Starts::NotWindows => !module.is_system(),
            Starts::Only(names) => names.iter().any(|name| name.eq_ignore_ascii_case(&module.name)),
        }
    }
}

/// Each pointer more is another pass over all pointers of the game.
pub const MOST_DEPTH: usize = 10;
/// Farther than this nearly every pointer would lead to the target.
pub const MOST_REACH: u64 = 0xF_FFFF;
/// Far more than one can choose from by hand: comparing after a restart does that.
pub const MOST_WAYS: usize = 100_000;
/// With each number of pointers. They stay in memory during the search, 24 bytes each.
pub const MOST_PLACES: usize = 2_000_000;
/// Looks at this many places on all ways together: a few seconds. Only where nearly everything leads to nearly
/// everything it needs more.
const MOST_STEPS: u64 = 500_000_000;

/// What a search found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub all: Vec<Path>,
    pub cut: Cut,
    /// Its pointers did not all fit in memory: the rest was read again for each pointer on the way. Nothing is
    /// missing because of that.
    pub was_reread: bool,
}

/// What a search left out because there was too much of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// There were more than [`MOST_WAYS`], or too many to go through them all.
    pub ways: bool,
    /// More than [`MOST_PLACES`] places lead to the target with this many pointers, and maybe with more.
    pub places: Option<usize>,
}

/// For the progress: the pass that reads all memory takes about as long as this many of the others.
const FIRST_PASS: u64 = 4;

/// The shortest ways first, and all from Windows' own libraries last: those are mostly chance.
///
/// Reads the pointers of the game once ([`Map`]). Goes backwards from the target, one pass over them for each pointer
/// on the way, and then forwards along all that was found. Left out are ways that a shorter one always lasts as long
/// as: through another place where a way may start, and through the same object twice.
pub fn find(
    memory: &dyn Memory,
    regions: &[Region],
    modules: &[Module],
    pointer_size: usize,
    target: u64,
    settings: &Settings,
    progress: &Progress,
) -> Found {
    let limits = Limits { room: map::free_room(), places: MOST_PLACES, ways: MOST_WAYS, steps: MOST_STEPS };
    find_within(limits, memory, regions, modules, pointer_size, target, settings, progress)
}

/// Apart from the constants, so that the tests can reach them.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// How many bytes the map of the pointers may take.
    room: u64,
    places: usize,
    ways: usize,
    steps: u64,
}

#[expect(clippy::too_many_arguments)]
fn find_within(
    limits: Limits,
    memory: &dyn Memory,
    regions: &[Region],
    modules: &[Module],
    pointer_size: usize,
    target: u64,
    settings: &Settings,
    progress: &Progress,
) -> Found {
    let farthest = settings.ends.iter().copied().fold(settings.reach, u64::max);
    let map = Map::new(memory, regions, pointer_size, target, farthest, limits.room);
    progress.total.store(map.len() as u64 * (FIRST_PASS + settings.depth as u64 - 1), Relaxed);

    let mut cut = Cut::default();
    let mut rows = vec![vec![Node { at: target, value: 0, rest: 0 }]];
    let mut reaches: Vec<Reach> = Vec::new();
    // Where ways start, by the number of pointers.
    let mut starts: Vec<Vec<Node>> = Vec::new();
    for step in 0..settings.depth {
        // Backwards: the last one is next to the target.
        let known = settings.ends.iter().rev().nth(step).copied();
        let reach = known.map_or((0, settings.reach), |offset| (offset, offset));
        let next = &rows[step];
        let (Some(first), Some(last)) = (next.first(), next.last()) else { break };
        let range = first.at.saturating_sub(reach.1).max(1)..=last.at.saturating_sub(reach.0);
        let leads = Leads::new(next);
        // Where there is no room for all: small offsets are less likely to be chance.
        let places = Mutex::new([Best::new(limits.places), Best::new(limits.places)]);
        // What adds up to more than this has no room any more.
        let bounds = [const { AtomicU64::new(u64::MAX) }; 2];
        let counts = [Counts::new(settings.reach), Counts::new(settings.reach)];
        (0..map.len()).into_par_iter().for_each_init(<(Scratch, Vec<_>)>::default, |(scratch, hits), piece| {
            if progress.cancel.load(Relaxed) {
                return;
            }
            let part = map.range(piece);
            let near: Vec<&Module> =
                modules.iter().filter(|m| m.base < part.end && part.start < m.base + m.size).collect();
            // After the last step nothing is looked for but starts.
            let is_last = step + 1 == settings.depth;
            if is_last && !near.iter().any(|m| settings.starts.allows(m)) {
                progress.done.fetch_add(if step == 0 { FIRST_PASS } else { 1 }, Relaxed);
                return;
            }
            let most = bounds.each_ref().map(|bound| bound.load(Relaxed));
            let reach = if near.is_empty() { (reach.0, reach.1.min(most[0])) } else { reach };
            map.each(piece, scratch, |at, value| {
                if !range.contains(&value) {
                    return;
                }
                let Some(rest) = leads.rest(value, reach) else { return };
                let module = near.iter().find(|m| (m.base..m.base + m.size).contains(&at));
                let may_start = step + 1 >= settings.ends.len() && module.is_some_and(|m| settings.starts.allows(m));
                if rest <= most[usize::from(may_start)] && at != target && (may_start || !is_last) {
                    hits.push((may_start, (rest, at), value));
                }
            });
            if !hits.is_empty() {
                for (i, (bound, counts)) in bounds.iter().zip(&counts).enumerate() {
                    let rests = hits.iter().filter(|hit| usize::from(hit.0) == i).map(|hit| hit.1.0);
                    bound.fetch_min(counts.add(rests, limits.places), Relaxed);
                }
                let most = bounds.each_ref().map(|bound| bound.load(Relaxed));
                hits.retain(|(may_start, key, _)| key.0 <= most[usize::from(*may_start)]);
                let mut places = places.lock().unwrap_or_else(PoisonError::into_inner);
                for (may_start, key, value) in hits.drain(..) {
                    places[usize::from(may_start)].push(key, value);
                }
            }
            progress.done.fetch_add(if step == 0 { FIRST_PASS } else { 1 }, Relaxed);
        });
        if progress.cancel.load(Relaxed) {
            return Found::default();
        }
        let [mut places, first] = places.into_inner().unwrap_or_else(PoisonError::into_inner).map(|best| {
            let (nodes, had_more) = best.finish();
            if had_more {
                cut.places.get_or_insert(step + 1);
            }
            nodes.into_iter().map(|((rest, at), value)| Node { at, value, rest }).collect::<Vec<_>>()
        });
        places.par_sort_unstable_by_key(|n| n.at);
        rows.push(places);
        starts.push(first);
        reaches.push(reach);
    }

    let was_reread = map.is_full();
    // The ways need room too.
    drop(map);

    let is_system: Vec<bool> = modules.iter().map(Module::is_system).collect();
    // Windows' own last, then the shortest first, then those of the game itself.
    let mut groups: BTreeMap<(bool, usize, bool), Vec<Node>> = BTreeMap::new();
    for (i, nodes) in starts.into_iter().enumerate() {
        for node in nodes {
            // The program itself comes first.
            let Some(module) = modules.iter().position(|m| (m.base..m.base + m.size).contains(&node.at)) else {
                continue;
            };
            groups.entry((is_system[module], i + 1, module != 0)).or_default().push(node);
        }
    }
    let mut all: Vec<Path> = Vec::new();
    let mut steps = limits.steps;
    for ((_, pointers, _), mut nodes) in groups {
        if all.len() >= limits.ways || steps == 0 {
            cut.ways = true;
            break;
        }
        let mut walk = Walk {
            rows: &rows,
            reaches: &reaches,
            ends: settings.ends.len(),
            progress,
            best: Best::new(limits.ways - all.len()),
            steps,
            values: Vec::new(),
            offsets: Vec::new(),
        };
        nodes.sort_unstable_by_key(|n| (n.rest, n.at));
        nodes.iter().for_each(|node| walk.start(node, pointers));
        steps = walk.steps;
        let (found, had_more) = walk.best.finish();
        let mut found: Vec<Path> = found.into_iter().map(|item| item.1).collect();
        cut.ways |= had_more || steps == 0;
        found.sort_by_cached_key(|p| (p.offsets.iter().fold(0, |sum: u64, o| sum.saturating_add(*o)), p.base));
        all.extend(found);
    }
    // The game went on meanwhile.
    all = all.into_par_iter().filter(|p| follow(memory, pointer_size, p) == Some(target)).collect();
    if progress.cancel.load(Relaxed) { Found::default() } else { Found { all, cut, was_reread } }
}

/// Where a way leads right now.
pub fn follow(memory: &dyn Memory, pointer_size: usize, path: &Path) -> Option<u64> {
    path.offsets.iter().try_fold(path.base, |at, offset| {
        let mut raw = [0; 8];
        memory.read(at, &mut raw[..pointer_size]).then(|| u64::from_le_bytes(raw).wrapping_add(*offset))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Parts of memory, each with its address.
    struct Game {
        parts: Vec<(u64, Vec<u8>)>,
        reads: AtomicUsize,
    }

    impl Memory for Game {
        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            self.reads.fetch_add(1, Relaxed);
            let bytes = self.parts.iter().find_map(|(base, bytes)| {
                let at = address.checked_sub(*base)? as usize;
                bytes.get(at..at + buffer.len())
            });
            bytes.map(|bytes| buffer.copy_from_slice(bytes)).is_some()
        }
    }

    impl Game {
        fn regions(&self) -> Vec<Region> {
            let region = |(base, bytes): &(u64, Vec<u8>)| Region {
                base: *base,
                size: bytes.len() as u64,
                writable: true,
                executable: false,
                mapped: false,
            };
            self.parts.iter().map(region).collect()
        }
    }

    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed >> 8
    }

    /// Two modules and three heaps, one of them larger than what is read at once, a third of it pointers.
    fn game(size: usize, seed: &mut u64) -> Game {
        let bases = if size == 8 {
            [0x7ff6_0000_0000, 0x7ffa_1234_0000, 0x1d0_0000_0000, 0x1d0_ffff_f000, 0x2f0_0000_0000]
        } else {
            [0x40_0000, 0x1000_0000, 0x50_0000, 0x800_0000, 0xf000_0000]
        };
        let sizes = [0x800, 0x800, 0x1000, 0x2000, 0x10_0800];
        let mut parts: Vec<_> = bases.into_iter().zip(sizes.map(|size| vec![0; size])).collect();
        for (_, bytes) in &mut parts {
            // The last one has them at its ends, so that they are as dense as in the others.
            let len = bytes.len() / size;
            for i in (0..len).filter(|i| *i < 200 || i + 200 > len) {
                let to = 2 + random(seed) as usize % 3;
                let far = if random(seed).is_multiple_of(2) { 0x800 } else { sizes[to] as u64 };
                let value = match random(seed) % 6 {
                    // Some lead to just before a part, or not to a whole pointer.
                    0 | 1 => bases[to] + random(seed) % far,
                    2 => bases[to] - random(seed) % 0x40,
                    3 => random(seed),
                    _ => 0,
                };
                bytes[i * size..][..size].copy_from_slice(&value.to_le_bytes()[..size]);
            }
        }
        Game { parts, reads: AtomicUsize::new(0) }
    }

    fn modules(game: &Game) -> [Module; 2] {
        let module = |i: usize, name: &str| Module {
            name: name.into(),
            path: String::new(),
            base: game.parts[i].0,
            size: game.parts[i].1.len() as u64,
        };
        [module(0, "game.exe"), module(1, "engine.dll")]
    }

    const PLENTY: Limits = Limits { room: 1 << 20, places: MOST_PLACES, ways: MOST_WAYS, steps: MOST_STEPS };

    /// The slow way, without a map or anything that saves time: all ways, best first, and with how many pointers there
    /// were too many places.
    fn all_ways(
        game: &Game,
        modules: &[Module],
        size: usize,
        target: u64,
        settings: &Settings,
        most: usize,
    ) -> (Vec<Path>, Option<usize>) {
        let mut words = Vec::new();
        for (base, bytes) in &game.parts {
            for (i, raw) in bytes.chunks_exact(size).enumerate().filter(|(_, raw)| raw.iter().any(|b| *b != 0)) {
                let mut whole = [0; 8];
                whole[..size].copy_from_slice(raw);
                words.push((base + (i * size) as u64, u64::from_le_bytes(whole)));
            }
        }
        // Where, what is there, and the least that the offsets from there add up to.
        type Place = (u64, u64, u64);
        let led_to = |row: &[Place], value: u64, (least, most): Reach| {
            let first = row.partition_point(|to| to.0 < value.saturating_add(least));
            let near = row[first..].iter().take_while(|to| to.0 - value <= most);
            near.map(|to| (to.0 - value, *to)).collect::<Vec<_>>()
        };
        let (mut rows, mut reaches, mut cut) = (vec![vec![(target, 0, 0)]], Vec::new(), None);
        let mut ways = Vec::new();
        for step in 0..settings.depth {
            let known = settings.ends.iter().rev().nth(step);
            reaches.push(known.map_or((0, settings.reach), |offset| (*offset, *offset)));
            let (mut places, mut starts) = (Vec::new(), Vec::new());
            for (at, value) in words.iter().filter(|word| word.0 != target) {
                let ends = led_to(&rows[step], *value, reaches[step]);
                let Some(rest) = ends.iter().map(|(offset, to)| offset + to.2).min() else { continue };
                let module = modules.iter().find(|m| (m.base..m.base + m.size).contains(at));
                if step + 1 >= settings.ends.len() && module.is_some_and(|m| settings.starts.allows(m)) {
                    starts.push((*at, *value, rest));
                } else if step + 1 < settings.depth {
                    places.push((*at, *value, rest));
                }
            }
            for row in [&mut places, &mut starts] {
                if row.len() > most {
                    cut.get_or_insert(step + 1);
                    row.sort_by_key(|place| (place.2, place.0));
                    row.truncate(most);
                }
                row.sort();
            }
            rows.push(places);
            // Each way so far: its base, its offsets, where it is now, and the objects it went through.
            let mut open: Vec<_> = starts.into_iter().map(|at| (at.0, Vec::new(), at, Vec::new())).collect();
            for pointers in (1..=step + 1).rev() {
                let mut longer = Vec::new();
                for (base, offsets, place, mut objects) in open {
                    if pointers >= settings.ends.len() && objects.contains(&place.1) {
                        continue;
                    }
                    objects.push(place.1);
                    for (offset, to) in led_to(&rows[pointers - 1], place.1, reaches[pointers - 1]) {
                        longer.push((base, [&offsets[..], &[offset]].concat(), to, objects.clone()));
                    }
                }
                open = longer;
            }
            ways.extend(open.into_iter().map(|(base, offsets, ..)| Path { base, offsets }));
        }
        ways.sort_by_key(|way| (rank(way, modules), way.offsets.clone()));
        (ways, cut)
    }

    /// The order of what is found: the shortest first, those of the game itself before others, small offsets first.
    fn rank(way: &Path, modules: &[Module]) -> (usize, bool, u64, u64) {
        let is_first = (modules[0].base..modules[0].base + modules[0].size).contains(&way.base);
        (way.offsets.len(), !is_first, way.offsets.iter().sum(), way.base)
    }

    #[test]
    fn a_map_finds_all_that_going_through_everything_does() {
        let mut seed = 0x1234_5678_9ABC;
        let (mut some, mut were_cut) = (0, 0);
        for round in 0..60 {
            let size = if round % 2 == 0 { 8 } else { 4 };
            let game = game(size, &mut seed);
            let modules = modules(&game);
            let (heap, bytes) = &game.parts[2 + random(&mut seed) as usize % 3];
            let target = heap + random(&mut seed) % bytes.len().min(0x800) as u64;
            let starts = if round % 3 == 0 { Starts::Only(vec!["engine.dll".into()]) } else { Starts::Any };
            let ends = if round % 5 == 0 { vec![random(&mut seed) % 0x40 * 4] } else { Vec::new() };
            let settings = Settings { depth: 1 + round % 4, reach: 0x40 << (round % 3), starts, ends };
            // Also with so little room that most places are left out.
            for places in [MOST_PLACES, 20, 3] {
                let (all, cut) = all_ways(&game, &modules, size, target, &settings, places);
                some += all.len();
                were_cut += usize::from(cut.is_some());
                for room in [0, 500, 1 << 20] {
                    let search = |ways| {
                        let limits = Limits { room, places, ways, ..PLENTY };
                        let (regions, progress) = (game.regions(), Progress::default());
                        find_within(limits, &game, &regions, &modules, size, target, &settings, &progress)
                    };
                    let before = game.reads.load(Relaxed);
                    let mut found = search(MOST_WAYS);
                    let reads = game.reads.load(Relaxed) - before;
                    let about = format!("{settings:?}, room for {room} and {places} places");
                    assert!(found.all.is_sorted_by_key(|way| rank(way, &modules)), "{about}");
                    found.all.sort_by_key(|way| (rank(way, &modules), way.offsets.clone()));
                    assert_eq!((&found.all, found.cut), (&all, Cut { ways: false, places: cut }), "{about}");
                    assert_eq!(found.was_reread, room < 1 << 20);
                    if room == 1 << 20 {
                        // Once, and at the end to see that the ways are still there.
                        let follows: usize = all.iter().map(|way| way.offsets.len()).sum();
                        assert!(reads <= 6 + follows, "{reads} for {follows}");
                    }
                    // Of those that add up to the same, any may be left out.
                    let best = search(10);
                    let ranks = |ways: &[Path]| {
                        ways.iter().take(10).map(|way| rank(way, &modules)).map(|r| (r.0, r.1, r.2)).collect::<Vec<_>>()
                    };
                    assert_eq!(ranks(&best.all), ranks(&all), "{about}");
                    assert!(best.all.len() <= 10 && (best.cut.ways || all.len() <= 10), "{about}");
                }
            }
        }
        assert!(some > 1000 && were_cut > 20, "only {some} ways to compare, {were_cut} times with places left out");
    }

    #[test]
    fn a_search_that_is_stopped_halfway_finds_nothing() {
        /// Is stopped while it is read for the so many-th time.
        struct Stopped<'a>(Game, usize, &'a Progress);
        impl Memory for Stopped<'_> {
            fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
                if self.0.reads.load(Relaxed) >= self.1 {
                    self.2.cancel.store(true, Relaxed);
                }
                self.0.read(address, buffer)
            }
        }
        // While it reads the first time, and with no room for a map also later on.
        for (reads, room) in [(0, 1 << 20), (3, 1 << 20), (8, 0)] {
            let progress = Progress::default();
            let game = Stopped(game(8, &mut 77), reads, &progress);
            let (regions, modules, target) = (game.0.regions(), modules(&game.0), game.0.parts[2].0 + 0x100);
            let limits = Limits { room, ..PLENTY };
            let found = find_within(limits, &game, &regions, &modules, 8, target, &Settings::default(), &progress);
            assert!(progress.cancel.load(Relaxed) && found.all.is_empty() && found.cut == Cut::default());
        }
    }
}
