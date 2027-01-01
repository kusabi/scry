//! Watches who calls a function of a test program (`examples/callers.rs`), in 64 and in 32 bit.

use scry_core::Memory;
use scry_core::process::Process;
use scry_core::watch::{Access, Caller, Entered, Hit, Kind, Watch, Watcher};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Game {
    child: Child,
    ask: ChildStdin,
    answers: BufReader<ChildStdout>,
    process: Arc<Process>,
    /// Where its functions are, in the order that it prints them.
    at: Vec<u64>,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Game {
    fn start(is_64: bool) -> Game {
        let bits = if is_64 { "x86_64" } else { "i686" };
        let program = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("callers-{bits}.exe"));
        let from = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/callers.rs");
        let target = format!("{bits}-pc-windows-msvc");
        let mut made = Command::new("rustc");
        let made = made.args(["--edition", "2024", "--target", &target, from, "-o"]).arg(&program).status();
        assert!(made.unwrap().success(), "is {target} installed? rustup target add {target}");
        let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut answers = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        answers.read_line(&mut line).unwrap();
        let at = line.split_whitespace().map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
        let process = Arc::new(Process::open(child.id()).unwrap());
        assert_eq!(process.is_64, is_64);
        Game { ask: child.stdin.take().unwrap(), child, answers, process, at }
    }

    /// Lets it do something, and waits until that is done.
    fn does(&mut self, what: &str) -> u64 {
        writeln!(self.ask, "{what}").unwrap();
        let mut line = String::new();
        self.answers.read_line(&mut line).unwrap();
        line.trim().parse().unwrap_or_else(|_| panic!("the game ended: {line:?}"))
    }

    /// The function around an address, as its place in the list: the last one that starts before it.
    fn function(&self, address: u64) -> usize {
        let before = self.at.iter().enumerate().filter(|(_, at)| **at <= address);
        before.max_by_key(|(_, at)| **at).unwrap().0
    }
}

const ADD: usize = 0;
const JUMP: usize = 1;
const EAT: usize = 2;
const POINTER: usize = 3;
const BY_JUMP: usize = 4;
const DRINK: usize = 5;
const WELL: usize = 6;
const TAVERN: usize = 7;

fn found(watch: &Watch) -> Vec<(Hit, Caller)> {
    // The calls before are worked out beside the game.
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let all: Vec<_> = watch.hits().into_iter().zip(watch.callers()).collect();
        let is_done = |(hit, caller): &(Hit, Caller)| {
            caller.function.is_some() && caller.ways.iter().map(|w| w.count).sum::<u64>() == hit.count
        };
        if all.iter().all(is_done) {
            return all;
        }
        assert!(Instant::now() < end, "{all:#X?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn check(is_64: bool) {
    let mut game = Game::start(is_64);
    let watcher = Watcher::start(game.process.clone()).unwrap();
    let mut rounds = 0;
    let watch = Watch::new(game.at[ADD], 1, Access::Callers, game.process.pointer_size());
    for kind in [Kind::Hardware, Kind::Software] {
        watch.set_wish(kind);
        watcher.add(&watch).unwrap();
        // It counts from the next time that the debugger looks.
        std::thread::sleep(Duration::from_millis(300));
        // Few enough for it to stay on, however busy this computer is.
        rounds += 10;
        game.does("10");
        assert!(!watch.was_too_much(), "{is_64} {kind:?}");
        let all = found(&watch);
        assert_eq!(all.len(), 5, "{all:#X?}");
        for (hit, caller) in &all {
            let from = game.function(hit.address);
            let entered = match from {
                POINTER => Entered::Pointer,
                BY_JUMP => Entered::Jump(game.at[JUMP]),
                _ => Entered::Directly,
            };
            let times = if from == DRINK { 2 } else { 1 };
            assert_eq!((caller.entered, hit.count), (entered, times * rounds), "{is_64} {kind:?} {from}");
            assert_eq!(caller.function.unwrap().start, game.at[from]);
            assert!(hit.last.is_before && hit.last.ip == watch.address);
            assert_eq!(hit.last.slots(game.process.pointer_size()).next(), Some(caller.returns_to));
            assert_eq!(caller.ways.len(), times as usize, "{is_64} {kind:?} {from}: {:#X?}", caller.ways);
            assert!(caller.ways.iter().all(|w| w.count == rounds && w.calls[0].is_certain));
            if from == DRINK {
                let mut before = caller.ways.iter().map(|w| game.function(w.calls[1].returns_to)).collect::<Vec<_>>();
                before.sort();
                assert_eq!(before, [WELL, TAVERN]);
            }
            if is_64 {
                assert!(caller.ways.iter().all(|w| !w.is_cut && w.calls.iter().all(|c| c.is_certain)));
            }
        }
        assert_eq!(all.iter().filter(|(hit, _)| game.function(hit.address) == EAT).count(), 2);
        watcher.remove(&watch);
        std::thread::sleep(Duration::from_millis(200));
        game.does("5");
        assert_eq!(watch.count(), 6 * rounds, "it is off");

        // Too often: it says so, and the game gets its speed back.
        let often = Watch::new(game.at[ADD], 1, Access::Callers, game.process.pointer_size());
        often.set_wish(kind);
        watcher.add(&often).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(often.is_running() && !often.was_too_much());
        let clock = {
            let often = often.clone();
            std::thread::spawn(move || {
                let moment = |is_there: &dyn Fn() -> bool| {
                    while !is_there() {
                        std::hint::spin_loop();
                    }
                    (often.count(), Instant::now())
                };
                let (before, began) = moment(&|| often.count() > 0);
                let (after, ended) = moment(&|| !often.is_running());
                (ended - began).as_secs_f64() * 1e6 / (after - before) as f64
            })
        };
        let calls = game.does("fast");
        assert!(!often.is_running() && often.was_too_much(), "{is_64} {kind:?} {often:?} {calls}");
        assert!(calls > 10 * often.count(), "{calls} {}", often.count());
        println!("64 bit: {is_64}, {kind:?}: off after {} of {calls} calls", often.count());
        println!("  {:.1} us each", clock.join().unwrap());
    }
    drop(watcher);
    game.does("5");
    assert_eq!(game.child.try_wait().unwrap(), None, "the game goes on");
    let first = game.process.read_vec(game.at[ADD], 1).unwrap()[0];
    assert_ne!(first, 0xcc);
}

#[test]
fn finds_who_calls_and_by_which_way() {
    check(true);
}

#[test]
fn finds_who_calls_and_by_which_way_in_32_bit() {
    check(false);
}
