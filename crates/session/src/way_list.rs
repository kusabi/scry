//! Which of the ways that were found are on show, and in which order. Worked out beside everything else: there may
//! be 100,000 of them, and what is at their end has to be read from the game.

use crate::pointers::{base_of, holds};
use crate::{Running, Session, Way, Ways};
use scry_core::Memory;
use scry_core::process::{Module, Process};
use scry_core::scan::Progress;
use scry_core::value::{Style, ValueType};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{TryRecvError, channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    /// The module it starts in, then where in there.
    Start,
    /// One of them, the one that is added first being 0.
    Offset(usize),
    /// Where it leads now.
    Address,
    /// What is there now.
    Value,
}

/// Only ways that fit all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    pub module: Option<String>,
    pub pointers: Option<usize>,
    /// These follow each other somewhere on the way.
    pub offsets: Vec<u64>,
    /// What they lead to now, as typed.
    pub value: Option<String>,
    /// How to read that. None for an entry without a value.
    pub kind: Option<(ValueType, Style)>,
    /// And whether the largest comes first.
    pub order: Option<(SortBy, bool)>,
}

impl Wish {
    /// All of them, as they were found.
    pub fn is_everything(&self) -> bool {
        self.module.is_none()
            && self.pointers.is_none()
            && self.offsets.is_empty()
            && self.value.is_none()
            && self.order.is_none()
    }

    /// Whether the game has to be read for it.
    pub fn needs_values(&self) -> bool {
        self.value.is_some() || matches!(self.order, Some((SortBy::Address | SortBy::Value, _)))
    }

    /// Whether the value makes sense.
    pub fn check(&self) -> Result<(), String> {
        match (&self.value, self.kind) {
            (None, _) => Ok(()),
            (Some(_), None) => Err("this entry has no value".into()),
            (Some(text), Some((kind, style))) => holds(&vec![0; kind.size()], text, kind, style).map(|_| ()),
        }
    }

    fn fits(&self, way: &Way) -> bool {
        let offsets = &self.offsets;
        self.module.as_ref().is_none_or(|name| *name == way.module)
            && self.pointers.is_none_or(|count| count == way.offsets.len())
            && (offsets.is_empty() || way.offsets.windows(offsets.len()).any(|part| part == offsets))
    }
}

/// The places in `of.all` of those that fit.
pub struct Arranged {
    pub of: Arc<Ways>,
    pub wish: Wish,
    pub rows: Vec<usize>,
}

#[derive(Default)]
pub struct WayList {
    /// The last one that was finished. It may be about other ways than there are now.
    pub latest: Option<Arc<Arranged>>,
    running: Option<Running<Arranged>>,
}

impl WayList {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    fn cancel(&mut self) {
        if let Some(running) = self.running.take() {
            running.progress.cancel.store(true, Relaxed);
        }
    }

    pub(crate) fn poll(&mut self) {
        let Some(running) = &self.running else { return };
        match running.result.try_recv() {
            Ok(done) => self.latest = Some(Arc::new(done)),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
        }
        self.running = None;
    }
}

impl Session {
    /// The one before it is of no use any more.
    pub(crate) fn list_pointers(&mut self, wish: Wish) -> Result<(), String> {
        wish.check()?;
        let of = self.pointers.kept.clone().ok_or("there are no pointers to list")?;
        let (process, modules) = (self.process.clone(), self.modules.clone());
        self.pointers.list.cancel();
        let progress = Arc::new(Progress::default());
        let (send, result) = channel();
        self.pointers.list.running = Some(Running { result, progress: progress.clone() });
        std::thread::spawn(move || {
            if let Some(rows) = arrange(&of.all, &wish, process.as_deref(), &modules, &progress) {
                let _ = send.send(Arranged { of, wish, rows });
            }
        });
        Ok(())
    }
}

/// None when it was cancelled.
fn arrange(
    ways: &[Way],
    wish: &Wish,
    process: Option<&Process>,
    modules: &[Module],
    progress: &Progress,
) -> Option<Vec<usize>> {
    let mut rows: Vec<usize> = (0..ways.len()).filter(|i| wish.fits(&ways[*i])).collect();
    let mut keys = Vec::new();
    let by_address = matches!(wish.order, Some((SortBy::Address, _)));
    if wish.needs_values() {
        let mut bases: HashMap<&str, Option<u64>> = HashMap::new();
        let mut kept = Vec::new();
        for i in rows {
            if progress.cancel.load(Relaxed) {
                return None;
            }
            let way = &ways[i];
            let base = *bases.entry(&way.module).or_insert_with(|| base_of(&way.module, modules));
            let at = process.zip(base).and_then(|(process, base)| way.follow_from(process, base));
            let read = |(kind, style): (ValueType, Style)| Some((process?.read_vec(at?, kind.size())?, kind, style));
            let value = wish.kind.and_then(read);
            let fits = |text: &String| {
                value.as_ref().is_some_and(|(b, kind, style)| holds(b, text, *kind, *style) == Ok(true))
            };
            if wish.value.as_ref().is_none_or(fits) {
                kept.push(i);
                keys.push(match by_address {
                    true => at.map(|at| Key::Whole(at.into())),
                    false => value.map(|(b, kind, style)| Key::new(&b, kind, style)),
                });
            }
        }
        rows = kept;
    }
    let Some((by, is_down)) = wish.order else { return Some(rows) };
    let turn = |order: Ordering| if is_down { order.reverse() } else { order };
    // Those that are equal stay as they were found: the shortest first.
    match by {
        SortBy::Start => {
            let mut names: Vec<&str> = rows.iter().map(|i| ways[*i].module.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            names.sort_by_key(|name| name.to_lowercase());
            let places: HashMap<&str, usize> = names.into_iter().enumerate().map(|(i, name)| (name, i)).collect();
            let key = |i: &usize| (places[ways[*i].module.as_str()], ways[*i].start);
            let mut keyed: Vec<_> = rows.iter().map(|i| (key(i), *i)).collect();
            keyed.sort_by(|a, b| turn(a.0.cmp(&b.0)));
            rows = keyed.into_iter().map(|(_, i)| i).collect();
        }
        SortBy::Offset(which) => rows.sort_by(|a, b| {
            match (ways[*a].offsets.get(which), ways[*b].offsets.get(which)) {
                (Some(a), Some(b)) => turn(a.cmp(b)),
                // The shorter ones are last, whichever way.
                (a, b) => a.is_none().cmp(&b.is_none()),
            }
        }),
        SortBy::Address | SortBy::Value => {
            keys.resize(rows.len(), None);
            let mut keyed: Vec<_> = keys.into_iter().zip(rows).collect();
            keyed.sort_by(|(a, _), (b, _)| match (a, b) {
                (Some(a), Some(b)) => turn(a.order(b)),
                // Those that lead nowhere are last, whichever way.
                _ => a.is_none().cmp(&b.is_none()),
            });
            rows = keyed.into_iter().map(|(_, i)| i).collect();
        }
    }
    (!progress.cancel.load(Relaxed)).then_some(rows)
}

/// What a value is sorted by.
#[derive(Clone, Debug)]
enum Key {
    Whole(i128),
    Float(f64),
    Text(String),
}

impl Key {
    fn new(bytes: &[u8], kind: ValueType, style: Style) -> Self {
        // In hexadecimal nothing is shown as negative.
        let text = kind.format(bytes, Style { signed: style.signed && !style.hex, hex: false });
        let number = match kind {
            ValueType::Text { .. } => return Key::Text(text.to_lowercase()),
            ValueType::Bytes { .. } => return Key::Text(text),
            ValueType::Pointer { .. } => i128::from_str_radix(&text, 16).ok(),
            ValueType::Number { .. } | ValueType::Bits { .. } => text.parse().ok(),
        };
        match (number, kind) {
            (_, ValueType::Number { kind, .. }) if kind.is_float() => Key::Float(text.parse().unwrap_or(f64::NAN)),
            (Some(number), _) => Key::Whole(number),
            (None, _) => Key::Text(text),
        }
    }

    /// All in one list are of the same kind.
    fn order(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Key::Whole(a), Key::Whole(b)) => a.cmp(b),
            (Key::Float(a), Key::Float(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scry_core::value::Number;

    fn way(module: &str, start: u64, offsets: &[u64]) -> Way {
        Way { module: module.into(), start, offsets: offsets.into() }
    }

    fn rows(ways: &[Way], wish: Wish) -> Vec<usize> {
        arrange(ways, &wish, None, &[], &Progress::default()).unwrap()
    }

    #[test]
    fn ways_are_filtered_and_sorted() {
        let ways = [
            way("game.exe", 0x20, &[0x18]),
            way("Engine.dll", 0x90, &[0x18, 0x24]),
            way("game.exe", 0x10, &[0x8, 0x24]),
            way("game.exe", 0x100, &[0x18, 0x8, 0x24]),
        ];
        let only = |change: fn(&mut Wish)| {
            let mut wish = Wish::default();
            change(&mut wish);
            rows(&ways, wish)
        };
        assert_eq!(only(|_| ()), [0, 1, 2, 3]);
        assert_eq!(only(|w| w.module = Some("game.exe".into())), [0, 2, 3]);
        assert_eq!(only(|w| w.pointers = Some(2)), [1, 2]);
        assert_eq!(only(|w| w.offsets = vec![0x8, 0x24]), [2, 3]);
        assert_eq!(only(|w| w.offsets = vec![0x18, 0x24]), [1], "one right after the other");
        assert_eq!(only(|w| (w.module, w.pointers) = (Some("game.exe".into()), Some(2))), [2]);
        assert_eq!(only(|w| w.order = Some((SortBy::Start, false))), [1, 2, 0, 3]);
        assert_eq!(only(|w| w.order = Some((SortBy::Start, true))), [3, 0, 2, 1]);
        assert_eq!(only(|w| w.order = Some((SortBy::Offset(0), true))), [0, 1, 3, 2], "equal ones stay in order");
        assert_eq!(only(|w| w.order = Some((SortBy::Offset(1), false))), [3, 1, 2, 0]);
        assert_eq!(only(|w| w.order = Some((SortBy::Offset(1), true))), [1, 2, 3, 0], "none is last either way");
        let kind = Some((ValueType::number(Number::Int), Style::default()));
        let value = |text: &str| Wish { value: Some(text.into()), kind, ..Default::default() };
        assert!(rows(&ways, value("5")).is_empty(), "without a game nothing leads anywhere");
        assert!(value("many").check().is_err() && value("5").check().is_ok());
        assert_eq!(rows(&ways, Wish { order: Some((SortBy::Value, true)), kind, ..Default::default() }), [0, 1, 2, 3]);
        assert_eq!(only(|w| w.order = Some((SortBy::Value, false))), [0, 1, 2, 3], "no value to read");
    }

    #[test]
    fn values_are_sorted_as_they_are_shown() {
        let order =
            |kind: ValueType, style, a: &[u8], b: &[u8]| Key::new(a, kind, style).order(&Key::new(b, kind, style));
        let int = ValueType::number(Number::Int);
        let (plain, hex) = (Style::default(), Style { hex: true, ..Default::default() });
        assert_eq!(order(int, plain, &(-5i32).to_le_bytes(), &9i32.to_le_bytes()), Ordering::Less);
        assert_eq!(order(int, hex, &(-5i32).to_le_bytes(), &9i32.to_le_bytes()), Ordering::Greater);
        assert_eq!(order(int, plain, &10i32.to_le_bytes(), &9i32.to_le_bytes()), Ordering::Greater);
        let float = ValueType::number(Number::Float);
        assert_eq!(order(float, plain, &1e20f32.to_le_bytes(), &2.5f32.to_le_bytes()), Ordering::Greater);
        let text = ValueType::Text { len: 2, wide: false, stop_at_zero: true };
        assert_eq!(order(text, plain, b"ab", b"B\0"), Ordering::Less);
        assert_eq!(order(ValueType::Pointer { size: 8 }, plain, &[0x10; 8], &[0x9; 8]), Ordering::Greater);
    }
}
