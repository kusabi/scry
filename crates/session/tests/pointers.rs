//! Pointers that are kept over a restart of the game and of scry.

use scry_core::address::describe;
use scry_core::pointers::{Settings, Starts};
use scry_core::value::{Number, Style, ValueType};
use scry_session::{Action, Aim, Session, SortBy, Way, Wish};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Leads to the gold in the same way in every run.
static ROOT: AtomicU64 = AtomicU64::new(0);
/// Leads close to the gold, but not at the same distance in the next run.
static CHANCE: AtomicU64 = AtomicU64::new(0);

/// Not a test: the game that is started again.
#[test]
#[ignore]
fn game() {
    let run: usize = std::env::var("RUN").unwrap().parse().unwrap();
    let mut gold: Box<[i32; 64]> = Box::new(std::array::from_fn(|i| i as i32));
    gold[32] = 4000 + run as i32;
    let player = Box::new([0u64, 0, &raw const *gold as u64]);
    ROOT.store(&raw const *player as u64, Ordering::SeqCst);
    CHANCE.store(&raw const gold[32 - 4 * run] as u64, Ordering::SeqCst);
    println!("\nplaces {:X} {:X} {:X}", &raw const gold[32] as u64, ROOT.as_ptr() as u64, CHANCE.as_ptr() as u64);
    std::thread::sleep(Duration::from_secs(120));
    std::hint::black_box((&gold, &player));
}

struct Game(Child);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The game, where the gold is, and the two ways to it.
fn start(s: &mut Session, run: usize) -> (Game, u64, [Way; 2]) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["game", "--exact", "--ignored", "--nocapture"]).env("RUN", run.to_string());
    let mut game = Game(command.stdout(Stdio::piped()).spawn().unwrap());
    let lines = BufReader::new(game.0.stdout.take().unwrap()).lines();
    let places = lines.map_while(Result::ok).find_map(|l| l.strip_prefix("places ").map(String::from)).unwrap();
    let places: Vec<u64> = places.split(' ').map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
    s.apply(Action::Attach(game.0.id())).unwrap();
    let way = |at: u64, offsets: &[u64]| {
        let text = describe(at, &s.modules);
        let (module, start) = text.trim_start_matches('"').split_once("\"+").unwrap();
        Way { module: module.into(), start: u64::from_str_radix(start, 16).unwrap(), offsets: offsets.into() }
    };
    let ways = [way(places[1], &[0x10, 0x80]), way(places[2], &[0x10 * run as u64])];
    (game, places[0], ways)
}

fn kept(s: &Session) -> Vec<Way> {
    s.pointers.kept.as_ref().map(|k| k.all.clone()).unwrap_or_default()
}

fn search(s: &mut Session, target: u64, settings: Settings) -> Result<(), String> {
    s.apply(Action::FindPointers { name: "Gold".into(), target, settings })?;
    wait(s);
    Ok(())
}

/// The error is why none is left.
fn compare(s: &mut Session, aim: Aim) -> Result<(), String> {
    let before = s.messages.len();
    s.apply(Action::ComparePointers(aim))?;
    wait(s);
    s.messages[before..].iter().find(|m| m.is_error).map_or(Ok(()), |m| Err(m.text.clone()))
}

fn wait(s: &mut Session) {
    let since = Instant::now();
    while s.pointers.progress().is_some() {
        assert!(since.elapsed() < Duration::from_secs(60), "took too long");
        std::thread::sleep(Duration::from_millis(5));
        s.poll();
    }
}

#[test]
fn a_search_keeps_to_its_settings() {
    let mut s = Session::default();
    let (_game, gold, [root, chance]) = start(&mut s, 1);
    let game = Starts::Only(vec![root.module.to_uppercase()]);
    let settings = Settings { depth: 2, reach: 0x80, starts: game, ends: vec![0x10, 0x80] };
    search(&mut s, gold, settings.clone()).unwrap();
    assert_eq!(kept(&s), std::slice::from_ref(&root));
    compare(&mut s, Aim::Address(gold)).unwrap();
    assert_eq!(s.pointers.kept.as_ref().unwrap().settings, settings, "still known after comparing");
    search(&mut s, gold, Settings { depth: 1, starts: Starts::NotWindows, ..Default::default() }).unwrap();
    let short = kept(&s);
    assert!(short.contains(&chance) && short.iter().all(|w| w.offsets.len() == 1), "{short:?}");

    let elsewhere = Starts::Only(vec!["not there.dll".into()]);
    let wrong = search(&mut s, gold, Settings { starts: elsewhere, ..Default::default() }).unwrap_err();
    assert!(wrong.contains("none of the chosen modules"), "{wrong}");
    assert!(search(&mut s, gold, Settings { depth: 99, ..Default::default() }).is_err());
    assert_eq!(kept(&s), short);
}

/// What the ways lead to is read from the game for it.
#[test]
fn ways_are_listed_by_what_they_lead_to() {
    let mut s = Session::default();
    let (_game, _, [root, chance]) = start(&mut s, 1);
    let file = std::env::temp_dir().join(format!("scry-list-{}.pointers", std::process::id()));
    // Gold 32 is 4001, the one before it 31. The last one leads nowhere.
    let way = |way: &Way, last: u64| {
        let offsets: String = way.offsets[..way.offsets.len() - 1].iter().map(|o| format!(" {o:X}")).collect();
        format!("way {}{offsets} {last:X}\n", way.address())
    };
    let ways = [way(&root, 0x80), way(&root, 0x7C), way(&chance, 0x10), way(&root, 0x7FFF_FFFF_0000)];
    std::fs::write(&file, format!("scry pointers 1\n{}", ways.concat())).unwrap();
    s.apply(Action::OpenPointers(file.clone())).unwrap();
    std::fs::remove_file(&file).unwrap();
    let kind = Some((ValueType::number(Number::Int), Style::default()));
    let mut rows = |wish: Wish| {
        s.apply(Action::ListPointers(wish.clone())).unwrap();
        let since = Instant::now();
        while s.pointers.list.is_running() {
            assert!(since.elapsed() < Duration::from_secs(60), "took too long");
            std::thread::sleep(Duration::from_millis(1));
            s.poll();
        }
        let list = s.pointers.list.latest.clone().unwrap();
        assert_eq!(list.wish, wish);
        list.rows.clone()
    };
    let by_value = |is_down| Wish { order: Some((SortBy::Value, is_down)), kind, ..Default::default() };
    assert_eq!(rows(by_value(false)), [1, 0, 2, 3]);
    assert_eq!(rows(by_value(true)), [0, 2, 1, 3], "what leads nowhere is always last");
    // By address: 31, then the gold twice.
    let by_address = |is_down| Wish { order: Some((SortBy::Address, is_down)), ..Default::default() };
    assert_eq!(rows(by_address(false))[..3], [1, 0, 2]);
    assert_eq!(rows(by_address(true)).iter().filter(|row| **row != 3).collect::<Vec<_>>(), [&0, &2, &1]);
    assert_eq!(rows(Wish { value: Some("4001".into()), kind, ..Default::default() }), [0, 2]);
    assert_eq!(rows(Wish { value: Some("4001".into()), pointers: Some(1), kind, ..Default::default() }), [2]);
}

#[test]
fn a_saved_search_is_compared_after_a_restart() {
    let file = std::env::temp_dir().join(format!("scry-{}.pointers", std::process::id()));
    let mut s = Session::default();
    let (game, gold, [root, chance]) = start(&mut s, 1);
    search(&mut s, gold, Settings::default()).unwrap();
    let first = kept(&s);
    assert!(first.contains(&root) && first.contains(&chance), "{first:?}");
    s.apply(Action::SavePointers(file.clone())).unwrap();
    // An emptied list comes back too.
    s.apply(Action::ForgetPointers).unwrap();
    assert!(s.pointers.kept.is_none());
    s.apply(Action::UndoPointers).unwrap();
    assert_eq!(kept(&s), first);
    drop(game);
    s.apply(Action::Detach).unwrap();
    assert_eq!(kept(&s), first, "the end of the game is no reason to forget them");
    assert!(s.apply(Action::ComparePointers(Aim::Address(gold))).is_err(), "no game");

    // Scry was closed as well.
    let mut s = Session::default();
    let (game, gold, _) = start(&mut s, 2);
    s.apply(Action::OpenPointers(file.clone())).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!((kept(&s), s.pointers.kept.as_ref().unwrap().name.as_str()), (first.clone(), "Gold"));
    let wrong = compare(&mut s, Aim::Address(0x10)).unwrap_err();
    assert!(wrong.contains("kept as they were") && kept(&s) == first, "{wrong}");
    compare(&mut s, Aim::Address(gold)).unwrap();
    let second = kept(&s);
    assert!(second.contains(&root) && !second.contains(&chance), "{second:?}");
    let leads = |s: &Session, way: &Way| way.follow(s.process.as_ref().unwrap(), &s.modules);
    assert!(second.iter().all(|w| leads(&s, w) == Some(gold)));
    assert_eq!(s.pointers.kept.as_ref().unwrap().before, Some(first.len()));

    // Once more in the third run, by what the value is there. The first ones come back for it.
    s.apply(Action::UndoPointers).unwrap();
    assert_eq!(kept(&s), first);
    drop(game);
    let (_game, gold, _) = start(&mut s, 3);
    let kind = ValueType::number(Number::Int);
    let value = |text: &str| Aim::Value { text: text.into(), kind, style: Style::default() };
    assert!(compare(&mut s, value("much")).unwrap_err().contains("not a number"));
    compare(&mut s, value("4003")).unwrap();
    let third = kept(&s);
    assert!(third.contains(&root) && !third.contains(&chance), "{third:?}");
    assert_eq!(leads(&s, &root), Some(gold));
}
