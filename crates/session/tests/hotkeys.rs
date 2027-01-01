//! With keys and a window in front of the test's own, on this test's own memory.

use scry_core::scan::{Kind, Need, Options, Test};
use scry_core::value::Number;
use scry_session::{Action, GameKey, HotkeyAction, Session};
use scry_table::{Hotkey, NodeId, Place};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CTRL: u16 = 17;
const F2: u16 = 113;
const F3: u16 = 114;

struct Bench {
    session: Arc<Mutex<Session>>,
    down: Arc<Mutex<Vec<u16>>>,
    /// These go down in the middle of the next look, right after its first key was read.
    late: Arc<Mutex<Vec<u16>>>,
    front: Arc<AtomicU32>,
    /// How often the keys were looked at, and when that was last.
    looks: Arc<Mutex<(u32, Instant)>>,
}

impl Bench {
    /// Attached to this test, which stands for the game as well as for scry.
    fn new() -> Self {
        let session = Session::start();
        let (down, front) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU32::new(std::process::id())));
        let late = Arc::new(Mutex::new(Vec::new()));
        let looks = Arc::new(Mutex::new((0, Instant::now())));
        {
            let mut s = session.lock().unwrap();
            let (keys, window, late, looks) = (down.clone(), front.clone(), late.clone(), looks.clone());
            s.hotkeys.keyboard.is_down = Arc::new(move |key| {
                let (mut looks, mut keys) = (looks.lock().unwrap(), keys.lock().unwrap());
                let is_down = keys.contains(&key);
                // One look asks for several keys at once, and the next comes 10 ms later.
                if looks.1.elapsed() > Duration::from_millis(5) {
                    looks.0 += 1;
                    keys.append(&mut late.lock().unwrap());
                }
                looks.1 = Instant::now();
                is_down
            });
            s.hotkeys.keyboard.front = Arc::new(move || window.load(Relaxed));
            s.apply(Action::Attach(std::process::id())).unwrap();
        }
        Bench { session, down, late, front, looks }
    }

    fn with<R>(&self, work: impl FnOnce(&mut Session) -> R) -> R {
        work(&mut self.session.lock().unwrap())
    }

    fn add(&self, action: Action, hotkeys: &[(&[u16], HotkeyAction, &str)]) -> NodeId {
        let entry = self.with(|s| {
            let before = s.table.all_entries();
            s.apply(action).unwrap();
            let entry = s.table.all_entries().into_iter().find(|e| !before.contains(e)).unwrap();
            let mut change = s.entry_change(entry);
            change.hotkeys = hotkeys
                .iter()
                .map(|(keys, action, value)| Hotkey {
                    action: action.id().into(),
                    keys: keys.to_vec(),
                    value: (*value).into(),
                    ..Default::default()
                })
                .collect();
            s.apply(Action::EditEntry { entry, change: Box::new(change) }).unwrap();
            entry
        });
        self.pause();
        entry
    }

    fn value(&self, at: *const i32, hotkeys: &[(&[u16], HotkeyAction, &str)]) -> NodeId {
        let (address, var_type) = (format!("{:X}", at as u64), "4 Bytes".into());
        let place = Place::Inside(None);
        self.add(Action::AddAddress { address, description: "HP".into(), var_type, place }, hotkeys)
    }

    /// Until the keys were looked at several times. Without hotkeys nobody looks at them.
    fn pause(&self) {
        let (start, before) = (Instant::now(), self.looks.lock().unwrap().0);
        while self.looks.lock().unwrap().0 < before + 4 && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn press(&self, keys: &[u16]) {
        *self.down.lock().unwrap() = keys.to_vec();
        self.pause();
        self.down.lock().unwrap().clear();
        self.pause();
    }

    fn until(&self, what: &str, is_so: impl Fn(&mut Session) -> bool) {
        let start = Instant::now();
        while !self.with(&is_so) {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn peek(at: &i32) -> i32 {
    unsafe { std::ptr::read_volatile(at) }
}

#[test]
fn keys_change_values() {
    let hp = Box::new(50i32);
    let bench = Bench::new();
    let all: &[(&[u16], HotkeyAction, &str)] = &[
        (&[F2], HotkeyAction::Set, "1191"),
        (&[CTRL, F2], HotkeyAction::Add, "9"),
        (&[F3], HotkeyAction::Subtract, "200"),
    ];
    let entry = bench.value(&raw const *hp, all);
    bench.press(&[F2]);
    assert_eq!(peek(&hp), 1191);
    bench.press(&[F2, CTRL]);
    assert_eq!(peek(&hp), 1200, "the longer one only, and once however long it is down");
    bench.press(&[F3]);
    assert_eq!(peek(&hp), 1000);
    bench.press(&[CTRL]);
    assert_eq!(peek(&hp), 1000);

    // Not on from the other end.
    bench.with(|s| {
        s.apply(Action::SetSigned { entry, on: false }).unwrap();
        s.apply(Action::SetValue { entry, text: "150".into() }).unwrap();
    });
    bench.pause();
    bench.press(&[F3]);
    assert_eq!(peek(&hp), 150);
    bench.with(|s| {
        assert!(s.hotkeys.has_just_failed());
        assert!(s.messages.iter().any(|m| m.is_error && m.text.starts_with("HP: ")));
    });
}

#[test]
fn only_the_game_and_scry_are_listened_to() {
    let hp = Box::new(1i32);
    let bench = Bench::new();
    bench.value(&raw const *hp, &[(&[F2], HotkeyAction::Add, "1")]);
    bench.front.store(4, Relaxed);
    bench.press(&[F2]);
    assert_eq!(peek(&hp), 1, "another program is in front");
    bench.front.store(std::process::id(), Relaxed);
    bench.with(|s| s.hotkeys.is_held_back = true);
    bench.press(&[F2]);
    assert_eq!(peek(&hp), 1, "typing in Scry");
    bench.with(|s| (s.hotkeys.is_held_back, s.hotkeys.is_on) = (false, false));
    bench.press(&[F2]);
    assert_eq!(peek(&hp), 1, "turned off");
    bench.with(|s| s.hotkeys.is_on = true);
    bench.press(&[F2]);
    assert_eq!(peek(&hp), 2);

    // A key that is down while it becomes a hotkey does nothing before it is pressed again.
    bench.down.lock().unwrap().push(F3);
    bench.value(&raw const *hp, &[(&[F3], HotkeyAction::Set, "9")]);
    bench.pause();
    assert_eq!(peek(&hp), 2);
    bench.press(&[]);
    bench.press(&[F3]);
    assert_eq!(peek(&hp), 9);
}

#[test]
fn one_key_turns_several_cheats_on_and_off() {
    let hp = Box::new(5i32);
    let bench = Bench::new();
    let at = &raw const *hp as u64;
    let toggle: &[(&[u16], HotkeyAction, &str)] = &[(&[F2], HotkeyAction::Toggle, "")];
    let place = Place::Inside(None);
    let script = bench.add(Action::AddScript { description: "Gold".into(), place }, toggle);
    let value = bench.value(&raw const *hp, toggle);
    let text = format!("[ENABLE]\n{at:X}:\n  dd #42\n[DISABLE]\n{at:X}:\n  dd #5\n");
    bench.with(|s| {
        s.apply(Action::SetScript { entry: script, text }).unwrap();
        assert_eq!(s.others_with_keys(&[F2], Some(value)), ["Gold"]);
    });
    bench.pause();
    bench.press(&[F2]);
    bench.until("both on", |s| s.is_active(script) && s.is_active(value));
    assert_eq!(peek(&hp), 42);
    bench.press(&[F2]);
    bench.until("both off", |s| !s.is_active(script) && !s.is_active(value));
    assert_eq!(peek(&hp), 5);

    // Pressed during a look, it is still one press for both: the value must not be frozen before the script ran.
    bench.late.lock().unwrap().push(F2);
    bench.until("both on again", |s| s.is_active(script) && s.is_active(value));
    // Long enough for a frozen value to be written again.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(peek(&hp), 42);
}

#[test]
fn keys_of_the_users_own_scan_and_undo() {
    let hp = Box::new(1i32);
    let bench = Bench::new();
    let at = &raw const *hp as u64;
    let options = Options {
        kind: Kind::Number { kind: Number::Int, big_endian: false },
        align: 4,
        hex: false,
        writable: Need::Yes,
        executable: Need::Either,
        mapped: false,
        start: at,
        end: at + 3,
    };
    bench.with(|s| {
        s.set_game_keys(vec![(GameKey::Unchanged, vec![F2]), (GameKey::UndoScan, vec![CTRL, F2])]);
        s.apply(Action::FirstScan(options, Test::Unknown)).unwrap();
        assert_eq!(s.others_with_keys(&[F2], None), ["Next scan: unchanged"]);
    });
    bench.until("first scan", |s| s.scan.results.is_some());
    assert!(!bench.with(|s| s.scan.can_undo()));
    bench.pause();
    bench.press(&[F2]);
    bench.until("next scan", |s| s.scan.can_undo());
    bench.press(&[CTRL, F2]);
    assert!(!bench.with(|s| s.scan.can_undo()), "the longer keys undo, and do not scan");
    bench.press(&[CTRL, F2]);
    bench.with(|s| assert!(s.hotkeys.has_just_failed(), "nothing to undo"));
}

/// Not a test: the game in the one below.
#[test]
#[ignore]
fn wait_as_the_game() {
    std::thread::sleep(Duration::from_secs(20));
}

#[test]
fn keys_work_while_the_game_is_in_front() {
    let this = std::env::current_exe().unwrap();
    let mut game = std::process::Command::new(&this).args(["--ignored", "wait_as_the_game"]).spawn().unwrap();
    let bench = Bench::new();
    bench.with(|s| {
        s.apply(Action::Attach(game.id())).unwrap();
        // What is typed in Scry then does not matter.
        s.hotkeys.is_held_back = true;
    });
    bench.until("its modules", |s| s.process.as_ref().is_some_and(|p| p.modules().is_ok_and(|m| !m.is_empty())));
    bench.with(|s| s.apply(Action::Attach(game.id())).unwrap());
    let address = format!("\"{}\"", this.file_name().unwrap().to_string_lossy());
    let action = |place| Action::AddAddress { address, description: "MZ".into(), var_type: "2 Bytes".into(), place };
    let entry = bench.add(action(Place::Inside(None)), &[(&[F2], HotkeyAction::TurnOn, "")]);
    bench.press(&[F2]);
    let while_behind = bench.with(|s| s.is_active(entry));
    bench.front.store(game.id(), Relaxed);
    bench.press(&[F2]);
    let while_in_front =
        bench.with(|s| (s.is_active(entry), s.messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>()));
    game.kill().unwrap();
    game.wait().unwrap();
    assert!(!while_behind && while_in_front.0, "{while_in_front:?}");
}
