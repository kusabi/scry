//! Makes the clocks of a test program (`examples/clocks.rs`) faster and slower, in 64 and in 32 bit.

use scry_core::Memory;
use scry_core::condition::Condition;
use scry_core::process::Process;
use scry_core::speed::{Speed, check};
use scry_core::watch::{Access, Kind, Watch, Watcher};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

struct Game {
    child: Child,
    ask: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
    process: Arc<Process>,
}

/// All in units of 100 ns.
struct Sample {
    real: i64,
    clocks: Vec<i64>,
    day: i64,
    went_back: i64,
    jumped: i64,
}

fn sleep(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

fn program(is_64: bool) -> PathBuf {
    static MADE: [OnceLock<PathBuf>; 2] = [const { OnceLock::new() }; 2];
    let make = || {
        let bits = if is_64 { "x86_64" } else { "i686" };
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("clocks-{bits}.exe"));
        let from = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/clocks.rs");
        let target = format!("{bits}-pc-windows-msvc");
        let made =
            Command::new("rustc").args(["--edition", "2024", "--target", &target, from, "-o"]).arg(&out).status();
        assert!(made.unwrap().success(), "is {target} installed? rustup target add {target}");
        out
    };
    MADE[is_64 as usize].get_or_init(make).clone()
}

impl Game {
    fn start(is_64: bool) -> Game {
        let mut child =
            Command::new(program(is_64)).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("it starts");
        let mut answers = BufReader::new(child.stdout.take().unwrap());
        answers.read_line(&mut String::new()).unwrap();
        let process = Arc::new(Process::open(child.id()).unwrap());
        assert_eq!(process.is_64, is_64);
        Game { ask: child.stdin.take(), child, answers, process }
    }

    fn install(&self) -> Result<Speed, String> {
        Speed::install(&self.process, &self.process.modules().unwrap())
    }

    fn look(&mut self) -> Sample {
        writeln!(self.ask.as_mut().unwrap()).unwrap();
        let mut line = String::new();
        self.answers.read_line(&mut line).unwrap();
        let all: Vec<i64> = line.split_whitespace().map(|n| n.parse().unwrap()).collect();
        let [real, clocks @ .., day, went_back, jumped] = &all[..] else { panic!("the game ended: {line:?}") };
        Sample { real: *real, clocks: clocks.to_vec(), day: *day, went_back: *went_back, jumped: *jumped }
    }

    /// Every clock runs at that speed, and none has ever gone back or jumped.
    fn runs_at(&mut self, speed: f64) {
        // Until the change counts.
        sleep(200);
        let before = self.look();
        sleep(700);
        let after = self.look();
        let real = (after.real - before.real) as f64;
        for (n, (a, b)) in before.clocks.iter().zip(&after.clocks).enumerate() {
            let off = (b - a) as f64 - real * speed;
            // GetTickCount moves on every 16 ms only.
            assert!(off.abs() < 400_000.0 * speed.max(1.0), "clock {n} ran {} at {speed}", (b - a) as f64 / real);
        }
        self.is_well(&after);
    }

    fn is_well(&self, sample: &Sample) {
        assert_eq!((sample.went_back, sample.jumped), (0, 0), "it went back or jumped");
        assert!(sample.day < 1_000_000, "the time of day is off by {}", sample.day);
    }

    /// The code of Windows' modules that have clocks.
    fn code(&self) -> Vec<(u64, Vec<u8>)> {
        let modules = self.process.modules().unwrap();
        let is_one = |name: &str| ["ntdll.dll", "kernel32.dll", "kernelbase.dll", "winmm.dll"].contains(&name);
        let ours: Vec<_> = modules.iter().filter(|m| is_one(&m.name.to_lowercase())).collect();
        assert!(ours.len() >= 4);
        let is_theirs = |at: u64| ours.iter().any(|m| (m.base..m.base + m.size).contains(&at));
        let regions = self.process.regions().into_iter().filter(|r| r.executable && is_theirs(r.base));
        let read = |r: scry_core::process::Region| (r.base, self.process.read_vec(r.base, r.size as usize).unwrap());
        // Pages that were written to are regions of their own from then on.
        let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
        for (base, bytes) in regions.map(read) {
            match out.last_mut() {
                Some(last) if last.0 + last.1.len() as u64 == base => last.1.extend(bytes),
                _ => out.push((base, bytes)),
            }
        }
        out
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        drop(self.ask.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn all_clocks_follow(is_64: bool) {
    let mut game = Game::start(is_64);
    let code = game.code();
    game.runs_at(1.0);
    assert!(Speed::find(&game.process, &game.process.modules().unwrap()).is_none());

    let mut speed = game.install().unwrap();
    assert!(game.code() != code);
    game.runs_at(1.0);
    for wanted in [2.0, 0.5, 5.0, 0.1, 1.5] {
        speed.set(wanted).unwrap();
        assert_eq!(speed.speed(), wanted);
        game.runs_at(wanted);
        assert!(speed.was_asked());
    }
    // One change after the other, while all threads ask.
    for wanted in [5.0, 0.01, 3.0, 0.5, 5.0, 1.0, 2.0, 0.2].into_iter().cycle().take(100) {
        speed.set(wanted).unwrap();
        sleep(7);
    }
    speed.set(1.0).unwrap();
    game.runs_at(1.0);
    // Its clock is not the real one any more, and may not jump there.
    assert!(speed.ahead().abs() > 0.5);
    assert!(!speed.remove().unwrap());
    let ahead = (speed.ahead() * 1e7) as i64;
    let sample = game.look();
    for n in [1, 3, 6] {
        let off = sample.clocks[n] - sample.real - ahead;
        // Of each change, up to 16 ms of a clock with such steps may count to the speed before it.
        assert!(off.abs() < 10_000_000, "clock {n} is {off} further ahead than we say");
    }
    drop(speed);

    // Another Scry finds it as it is.
    let mut again = Speed::find(&game.process, &game.process.modules().unwrap()).unwrap();
    assert_eq!(again.speed(), 1.0);
    again.set(2.0).unwrap();
    drop(again);
    game.runs_at(2.0);
    let mut third = game.install().unwrap();
    assert_eq!(third.speed(), 2.0);
    third.set(3.0).unwrap();
    game.runs_at(3.0);
}

fn windows_gets_its_code_back(is_64: bool) {
    let mut game = Game::start(is_64);
    let code = game.code();
    for _ in 0..10 {
        let speed = game.install().unwrap();
        assert!(game.code() != code);
        sleep(20);
        assert!(speed.remove().unwrap());
        assert!(game.code() == code, "every byte is as it was");
    }
    game.runs_at(1.0);
}

#[test]
fn all_clocks_follow_64() {
    all_clocks_follow(true);
}

#[test]
fn all_clocks_follow_32() {
    all_clocks_follow(false);
}

#[test]
fn windows_gets_its_code_back_64() {
    windows_gets_its_code_back(true);
}

#[test]
fn windows_gets_its_code_back_32() {
    windows_gets_its_code_back(false);
}

#[test]
fn what_someone_else_changed_is_left_alone() {
    let mut game = Game::start(true);
    let modules = game.process.modules().unwrap();
    let at = scry_core::exports::find(&*game.process, &modules, "kernel32.GetTickCount64").unwrap();
    let old = game.process.read_vec(at, 16).unwrap();
    // Leads to a copy of itself: it has no addresses that depend on where it is.
    let copy = game.process.alloc(64, Some(at)).unwrap();
    game.process.write(copy, &game.process.read_vec(at, 32).unwrap()).unwrap();
    let mut jump = vec![0xe9];
    jump.extend((copy.wrapping_sub(at + 5) as u32).to_le_bytes());
    game.process.write(at, &jump).unwrap();
    let code = game.code();
    let error = game.install().err().unwrap();
    assert!(error.contains("GetTickCount64 was changed already"), "{error}");
    assert!(game.code() == code);

    // The other way round: somebody changes it after us.
    game.process.write(at, &old[..5]).unwrap();
    let speed = game.install().unwrap();
    game.process.write(at, &jump).unwrap();
    assert!(speed.remove().unwrap_err().contains("another program"));
    let sample = game.look();
    game.is_well(&sample);
}

/// Some thread may be at that breakpoint at each look. Then nothing is changed, and the user is to try again.
fn patient<T>(mut change: impl FnMut() -> Result<T, String>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        match change() {
            Err(problem) if problem.ends_with("try again") && Instant::now() < end => {}
            done => return done.unwrap(),
        }
    }
}

/// A breakpoint in the code of the very function, which is hit all the time.
#[test]
fn a_breakpoint_there_goes_on() {
    let mut game = Game::start(true);
    let code = game.code();
    let modules = game.process.modules().unwrap();
    let at = scry_core::exports::find(&*game.process, &modules, "kernel32.GetTickCount64").unwrap();
    let watcher = Watcher::start(game.process.clone()).unwrap();
    // It counts every time, and never stops the game.
    let watch = Watch::stop_at(at, 1, Access::Code, 8);
    watch.set_condition(Some(Condition::parse("rax != rax", Arc::default(), 8).unwrap()));
    watch.set_wish(Kind::Software);
    watcher.add(&watch).unwrap();
    let hits = |more: u64| {
        let wanted = watch.count() + more;
        (0..500).any(|_| {
            sleep(10);
            watch.count() >= wanted
        })
    };
    assert!(hits(5), "it is hit before");
    let mut speed = patient(|| game.install());
    assert!(hits(5), "it is hit while the function leads elsewhere");
    assert!(patient(|| speed.remove()));
    assert!(hits(5), "it is hit after");
    speed = patient(|| game.install());
    speed.set(2.0).unwrap();
    watcher.remove(&watch);
    game.runs_at(2.0);
    drop(watcher);
    assert!(game.code() != code);
    assert!(game.child.try_wait().unwrap().is_none(), "the game goes on");
}

#[test]
fn nobody_holds_themselves() {
    let process = Arc::new(Process::open(std::process::id()).unwrap());
    assert!(Speed::install(&process, &process.modules().unwrap()).err().unwrap().contains("own speed"));
}

#[test]
fn only_speeds_that_make_sense() {
    for speed in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e9, 0.0001] {
        let error = check(speed).unwrap_err();
        assert!(error.starts_with("The speed has to be"), "{error}");
    }
    for speed in [0.01, 0.5, 1.0, 100.0] {
        check(speed).unwrap();
    }
}
