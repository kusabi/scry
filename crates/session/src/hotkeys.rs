//! Keys that work while the game has the keyboard.
//!
//! A thread of its own looks at the keys of the table's hotkeys and of the user's own (`game_keys.rs`), and at
//! no others. That leaves them to the game too, which `RegisterHotKey` would not.

use crate::{Action, EntryKind, GameKey, Session};
use scry_core::keys;
use scry_core::scan::Results;
use scry_core::value::{Style, ValueType};
use scry_table::{Hotkey, NodeId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, TryLockError, Weak};
use std::time::{Duration, Instant};

/// What a hotkey can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Toggle,
    TurnOn,
    TurnOff,
    Set,
    Add,
    Subtract,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 6] = [
        HotkeyAction::Toggle,
        HotkeyAction::TurnOn,
        HotkeyAction::TurnOff,
        HotkeyAction::Set,
        HotkeyAction::Add,
        HotkeyAction::Subtract,
    ];

    /// What the original calls it in the file.
    pub fn id(self) -> &'static str {
        match self {
            HotkeyAction::Toggle => "Toggle Activation",
            HotkeyAction::TurnOn => "Activate",
            HotkeyAction::TurnOff => "Deactivate",
            HotkeyAction::Set => "Set Value",
            HotkeyAction::Add => "Increase Value",
            HotkeyAction::Subtract => "Decrease Value",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            HotkeyAction::Toggle => "Turn on or off",
            HotkeyAction::TurnOn => "Turn on",
            HotkeyAction::TurnOff => "Turn off",
            HotkeyAction::Set => "Set to",
            HotkeyAction::Add => "Add",
            HotkeyAction::Subtract => "Subtract",
        }
    }

    /// None for those we cannot do. They stay in the file.
    pub fn of(hotkey: &Hotkey) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id().eq_ignore_ascii_case(&hotkey.action))
    }

    pub fn has_value(self) -> bool {
        matches!(self, HotkeyAction::Set | HotkeyAction::Add | HotkeyAction::Subtract)
    }
}

/// Where the keys come from. Tests have their own.
#[derive(Clone)]
pub struct Keyboard {
    pub is_down: Arc<dyn Fn(u16) -> bool + Send + Sync>,
    /// The process whose window is in front.
    pub front: Arc<dyn Fn() -> u32 + Send + Sync>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard { is_down: Arc::new(keys::is_down), front: Arc::new(keys::front) }
    }
}

type Known = Arc<Both>;

/// All keys that are listened for: those of the table come first, then the user's own.
#[derive(Default)]
struct Both {
    entries: Vec<(NodeId, Hotkey)>,
    own: Vec<(GameKey, Vec<u16>)>,
}

impl Both {
    fn len(&self) -> usize {
        self.entries.len() + self.own.len()
    }

    fn keys(&self, index: usize) -> &[u16] {
        match self.entries.get(index) {
            Some((_, hotkey)) => &hotkey.keys,
            None => &self.own[index - self.entries.len()].1,
        }
    }
}

pub struct Hotkeys {
    pub is_on: bool,
    /// Whether they are to be heard.
    pub has_sound: bool,
    /// Scry itself needs the keys, for typing or in a popup.
    pub is_held_back: bool,
    pub keyboard: Keyboard,
    /// The user's own, set with `Session::set_game_keys`.
    pub(crate) own: Vec<(GameKey, Vec<u16>)>,
    /// All that have keys, and the table revision they are from.
    known: Known,
    pub(crate) known_for: Option<u64>,
    /// A scan that a key started, with the results from before it.
    pub(crate) scanning: Option<Option<Arc<Results>>>,
    /// Entries that are still being turned on or off, and whether that is to be heard.
    waiting: Vec<(NodeId, bool, bool)>,
    failed_at: Option<Instant>,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            is_on: true,
            has_sound: false,
            is_held_back: false,
            keyboard: Keyboard::default(),
            own: Vec::new(),
            known: Known::default(),
            known_for: None,
            scanning: None,
            waiting: Vec::new(),
            failed_at: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sound {
    On,
    Off,
    Failed,
}

impl Hotkeys {
    /// For another table.
    pub(crate) fn forget(&mut self) {
        self.known_for = None;
        self.waiting.clear();
    }

    /// Whether a sound has said so already.
    pub fn has_just_failed(&self) -> bool {
        self.failed_at.is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    }

    /// Each only once, however many entries share the key.
    fn play(&mut self, mut sounds: Vec<Sound>) {
        if sounds.contains(&Sound::Failed) {
            self.failed_at = Some(Instant::now());
            sounds = vec![Sound::Failed];
        }
        if !self.has_sound || sounds.is_empty() {
            return;
        }
        let mut tones = Vec::new();
        for (sound, own) in [
            (Sound::Off, [(880, 70), (587, 110)]),
            (Sound::On, [(587, 70), (880, 110)]),
            (Sound::Failed, [(220, 160), (196, 260)]),
        ] {
            if sounds.contains(&sound) {
                tones.extend(own);
            }
        }
        std::thread::spawn(move || keys::play(&tones));
    }
}

/// Looks at the keys until the session is gone.
pub(crate) fn listen(session: &Weak<Mutex<Session>>) {
    let mut listener = Listener::default();
    while let Some(session) = session.upgrade() {
        let pause = listener.look(&session);
        drop(session);
        std::thread::sleep(pause);
    }
}

#[derive(Default)]
struct Listener {
    known: Known,
    keyboard: Keyboard,
    /// Whether the keys of each were down the last time.
    was_down: Vec<bool>,
}

impl Listener {
    /// Returns how long to wait before the next look.
    fn look(&mut self, session: &Mutex<Session>) -> Duration {
        // The window may be at work for longer than a key is down: then it goes on with what it knew.
        let free = match session.try_lock() {
            Ok(s) => Some(s),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mut s) = free {
            self.keyboard = s.hotkeys.keyboard.clone();
            let known = s.known_hotkeys();
            drop(s);
            if !Arc::ptr_eq(&known, &self.known) {
                self.known = known;
                // A key that is still down from choosing it does nothing yet.
                self.was_down = self.are_down();
            }
        }
        if self.known.len() == 0 {
            return Duration::from_millis(50);
        }
        let are_down = self.are_down();
        let pressed: Vec<usize> = (0..are_down.len())
            .filter(|i| are_down[*i] && !self.was_down[*i])
            // F10 is not meant when Ctrl+F10 is there and Ctrl is down as well.
            .filter(|i| !(0..are_down.len()).any(|o| are_down[o] && is_part(self.known.keys(*i), self.known.keys(o))))
            .collect();
        self.was_down = are_down;
        if !pressed.is_empty() {
            let front = (self.keyboard.front)();
            let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
            if Arc::ptr_eq(&s.known_hotkeys(), &self.known) {
                s.press(&pressed, front);
            }
        }
        Duration::from_millis(10)
    }

    fn are_down(&self) -> Vec<bool> {
        // Each key is read once, or one pressed meanwhile would be down for some of those that share it only.
        let mut read = HashMap::new();
        let mut is_down = |key: u16| *read.entry(key).or_insert_with(|| (self.keyboard.is_down)(key));
        (0..self.known.len()).map(|i| self.known.keys(i).iter().all(|k| is_down(*k))).collect()
    }
}

/// Whether `more` has all of these keys, and others.
fn is_part(keys: &[u16], more: &[u16]) -> bool {
    keys.iter().all(|k| more.contains(k)) && more.iter().any(|k| !keys.contains(k))
}

impl Session {
    fn known_hotkeys(&mut self) -> Known {
        if self.hotkeys.known_for != Some(self.table.revision()) {
            let all = self.table.all_entries().into_iter();
            let all = all.flat_map(|e| self.table.hotkeys(e).into_iter().map(move |h| (e, h)));
            let entries = all.filter(|(_, h)| !h.keys.is_empty()).collect();
            self.hotkeys.known = Arc::new(Both { entries, own: self.hotkeys.own.clone() });
            self.hotkeys.known_for = Some(self.table.revision());
        }
        self.hotkeys.known.clone()
    }

    /// What else has a hotkey with the same keys: other entries, and the user's own.
    pub fn others_with_keys(&mut self, keys: &[u16], entry: Option<NodeId>) -> Vec<String> {
        let known = self.known_hotkeys();
        let is_same = |other: &[u16]| other.iter().all(|k| keys.contains(k)) && keys.iter().all(|k| other.contains(k));
        let entries = known.entries.iter().filter(|(e, h)| Some(*e) != entry && is_same(&h.keys));
        let mut others: Vec<NodeId> = entries.map(|k| k.0).collect();
        others.dedup();
        let own = known.own.iter().filter(|(_, k)| is_same(k)).map(|(key, _)| key.title().to_string());
        others.into_iter().map(|e| self.table.description(e)).chain(own).collect()
    }

    /// Does what the hotkeys say, unless the keys were for another program or for typing.
    fn press(&mut self, pressed: &[usize], front: u32) {
        let is_meant = match front == std::process::id() {
            true => !self.hotkeys.is_held_back,
            false => self.process.as_ref().is_some_and(|p| p.pid == front),
        };
        if !self.hotkeys.is_on || !is_meant {
            return;
        }
        let known = self.known_hotkeys();
        // What is to be on or off afterwards, or None for a value.
        let mut todo: Vec<(&(NodeId, Hotkey), HotkeyAction, Option<bool>)> = Vec::new();
        let mut failed = false;
        for index in pressed {
            let Some(one) = known.entries.get(*index) else {
                failed |= !self.do_game_key(known.own[*index - known.entries.len()].0);
                continue;
            };
            let Some(action) = HotkeyAction::of(&one.1) else { continue };
            let is_active = self.is_active(one.0);
            let on = match action {
                HotkeyAction::Toggle => Some(!is_active),
                HotkeyAction::TurnOn => Some(true),
                HotkeyAction::TurnOff => Some(false),
                _ => None,
            };
            let has_nothing = self.turning(one.0).is_some();
            if on.is_some() && (has_nothing || on == Some(is_active)) {
                continue;
            }
            todo.push((one, action, on));
        }
        // The latest goes off first, as it may build on one before it in the table.
        let (mut off, rest): (Vec<_>, Vec<_>) = todo.into_iter().partition(|t| t.2 == Some(false));
        off.reverse();
        let mut sounds = Vec::from_iter(failed.then_some(Sound::Failed));
        for ((entry, hotkey), action, on) in off.into_iter().chain(rest) {
            let entry = *entry;
            let done = match on {
                Some(on) => self.run(Action::Freeze { entry, on }),
                None => match self.next_value(entry, hotkey, action) {
                    Ok(text) => self.run(Action::SetValue { entry, text }),
                    Err(e) => {
                        let text = self.about(entry, e);
                        self.say(text, true);
                        false
                    }
                },
            };
            let sound = if on == Some(false) { &hotkey.off_sound } else { &hotkey.on_sound };
            match on {
                _ if !done => sounds.push(Sound::Failed),
                Some(on) if self.turning(entry).is_some() => self.hotkeys.waiting.push((entry, on, sound.is_some())),
                _ if sound.is_none() => {}
                Some(false) => sounds.push(Sound::Off),
                _ => sounds.push(Sound::On),
            }
        }
        self.hotkeys.play(sounds);
    }

    /// Says how those went that had to search first, and a scan.
    pub(crate) fn poll_hotkeys(&mut self) {
        let mut sounds = Vec::new();
        // In a full screen game the sound is what says that the next scan can be made.
        if self.scan.progress().is_none()
            && let Some(before) = self.hotkeys.scanning.take()
        {
            let is_new = self.scan.results.as_ref().map(Arc::as_ptr) != before.as_ref().map(Arc::as_ptr);
            sounds.push(if is_new { Sound::On } else { Sound::Failed });
        }
        if self.hotkeys.waiting.is_empty() && sounds.is_empty() {
            return;
        }
        for (entry, on, is_heard) in std::mem::take(&mut self.hotkeys.waiting) {
            if self.turning(entry).is_some() {
                self.hotkeys.waiting.push((entry, on, is_heard));
            } else if self.is_active(entry) != on {
                // Without an error the user has cancelled it.
                sounds.extend(self.turn_error.is_some().then_some(Sound::Failed));
            } else if is_heard {
                sounds.push(if on { Sound::On } else { Sound::Off });
            }
        }
        self.hotkeys.play(sounds);
    }

    /// The text of the value that the entry is to get.
    fn next_value(&mut self, entry: NodeId, hotkey: &Hotkey, action: HotkeyAction) -> Result<String, String> {
        let by = hotkey.value.trim();
        if action == HotkeyAction::Set {
            return Ok(hotkey.value.clone());
        }
        let EntryKind::Value(kind @ ValueType::Number { kind: number, .. }, style) = self.kind(entry) else {
            return Err("only numbers can be added to".into());
        };
        let plain = Style { hex: false, ..style };
        let bad = || format!("'{by}' is not a number");
        let address = self.address(entry)?;
        let now = self.read_at(address, kind, plain).ok_or("the value cannot be read right now")?;
        let is_less = action == HotkeyAction::Subtract;
        let text = if number.is_float() {
            let now: f64 = now.parse().map_err(|_| bad())?;
            let by: f64 = by.replace(',', ".").parse().map_err(|_| bad())?;
            (if is_less { now - by } else { now + by }).to_string()
        } else {
            let now: i128 = now.parse().map_err(|_| bad())?;
            let by = match by.strip_prefix("0x").or(style.hex.then_some(by)) {
                Some(digits) => i64::from_str_radix(digits, 16).map_err(|_| bad())? as i128,
                None => by.parse::<i64>().map_err(|_| bad())? as i128,
            };
            let new = if is_less { now - by } else { now + by };
            let bits = number.size() * 8;
            // Not on from the other end: 50 less 100 is not four billion.
            let range = if style.signed { -(1i128 << (bits - 1))..1i128 << (bits - 1) } else { 0..1i128 << bits };
            if !range.contains(&new) {
                return Err(format!("{new} does not fit in {}", number.name()));
            }
            new.to_string()
        };
        Ok(kind.format(&kind.parse(&text, plain, &[])?, style))
    }
}
