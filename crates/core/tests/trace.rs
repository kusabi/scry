//! Traces of test programs (`fight` of the session and `examples/trace.rs`), in 64 and in 32 bit. Whatever ends one,
//! the program has to run on.

use scry_core::Memory;
use scry_core::condition::Condition;
use scry_core::process::Process;
use scry_core::trace::{End, Plan, State, Trace};
use scry_core::watch::{Access, Flow, Kind, Method, SLOTS, Watch, Watcher, Why};
use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod made;

thread_local!(static METHOD: Cell<Method> = const { Cell::new(Method::Windows) });

fn debugger(process: Arc<Process>) -> Watcher {
    Watcher::start_with(process, METHOD.get()).unwrap()
}

/// The same test with the VEH debugger.
fn veh(test: impl FnOnce()) {
    METHOD.set(Method::Veh);
    test();
}

/// With a program of each kind.
fn in_both(test: impl Fn(bool) + Sync) {
    at_once([true, false], test);
}

/// All of these at the same time: they mostly wait.
fn at_once<T: Send>(cases: impl IntoIterator<Item = T>, test: impl Fn(T) + Sync) {
    let (method, test) = (METHOD.get(), &test);
    std::thread::scope(|scope| {
        let run = |case| {
            scope.spawn(move || {
                METHOD.set(method);
                test(case);
            })
        };
        for running in cases.into_iter().map(run).collect::<Vec<_>>() {
            if let Err(problem) = running.join() {
                std::panic::resume_unwind(problem);
            }
        }
    });
}

struct Game {
    // First: a game that is stopped cannot end before its debugger lets go.
    watcher: Option<Watcher>,
    child: Child,
    process: Arc<Process>,
    /// What it prints: where its functions and values are.
    at: Vec<u64>,
}

impl Drop for Game {
    fn drop(&mut self) {
        self.watcher = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(from: &str, is_64: bool) -> Game {
    let mut child = Command::new(made::program(from, is_64)).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let at = line.split_whitespace().map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
    let process = Arc::new(Process::open(child.id()).unwrap());
    assert_eq!(process.is_64, is_64);
    let watcher = Some(debugger(process.clone()));
    Game { watcher, child, process, at }
}

fn fight(is_64: bool) -> Game {
    start("../session/examples/fight.rs", is_64)
}

const RAT: usize = 1;
const APPLY_DAMAGE: usize = 2;
const ATTACK: usize = 3;
const UPDATE_BATTLE: usize = 4;

fn hard(is_64: bool) -> Game {
    start("examples/trace.rs", is_64)
}

const ROUND: usize = 0;
const SHORT: usize = 1;
const LOCKS: usize = 2;
const FAILS: usize = 3;
const WORK: usize = 4;
const CALLED_BACK: usize = 5;
const CALLS_BACK: usize = 6;
const ROUNDS: usize = 7;
const WORK_DONE: usize = 8;
const FAILS_SLOWLY: usize = 9;
const SLOW_DONE: usize = 10;

impl Game {
    fn watcher(&self) -> &Watcher {
        self.watcher.as_ref().unwrap()
    }

    fn plan(&self, from: usize) -> Plan {
        Plan::new(self.at[from])
    }

    fn trace(&self, plan: Plan) -> (Arc<Trace>, End) {
        let trace = self.watcher().trace(plan).unwrap();
        let end = done(&trace);
        (trace, end)
    }

    fn number(&self, at: u64) -> u32 {
        let Some(raw) = self.process.read_vec(at, 4) else {
            // Its memory goes a little before it has ended.
            let end = Instant::now() + Duration::from_secs(5);
            while self.process.is_alive() && Instant::now() < end {
                rest();
            }
            panic!("the game has ended: {:X?}", self.process.exit_code());
        };
        u32::from_le_bytes(raw.try_into().unwrap())
    }

    /// Both threads of `hard` do something again, for a while.
    fn runs_on(&mut self) {
        for _ in 0..2 {
            let before = [ROUNDS, WORK_DONE].map(|n| self.number(self.at[n]));
            let end = Instant::now() + Duration::from_secs(20);
            while [ROUNDS, WORK_DONE].iter().zip(before).any(|(n, before)| self.number(self.at[*n]) < before + 5) {
                assert_eq!(self.child.try_wait().unwrap(), None, "the game has ended");
                assert!(Instant::now() < end, "the game stands still");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Takes all places of the processor, so that breakpoints go into the code.
    fn crowd(&self) {
        for n in 0..SLOTS as u64 {
            let far = self.at[WORK_DONE] & !0xfff | 0xff0;
            self.watcher().add(&Watch::new(far + n, 1, Access::Any, 4)).unwrap();
        }
    }
}

/// For a loop that waits for something: without, it would take a processor from the games.
fn rest() {
    std::thread::sleep(Duration::from_micros(100));
}

fn done(trace: &Trace) -> End {
    let end = Instant::now() + Duration::from_secs(40);
    loop {
        if let State::Done(end) = trace.state() {
            return end;
        }
        assert!(Instant::now() < end, "it goes on, {:?} with {} lines", trace.state(), trace.count());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_fight_is_recorded_with_its_calls_folded() {
    in_both(|is_64| {
        let mut game = fight(is_64);
        let (trace, end) = game.trace(Plan { most: 3000, ..game.plan(UPDATE_BATTLE) });
        assert_eq!((end, trace.count()), (End::Full, 3000));
        trace.read(|r| {
            assert_eq!(r.lines[0].ip, game.at[UPDATE_BATTLE]);
            // Folded, all that one sees is one function after the other: no line of what they call.
            let level: Vec<usize> = r.shown(0, |_| false).into_iter().map(|(at, _)| at as usize).collect();
            let ends = level.iter().position(|at| r.lines[*at].depth < 0).unwrap();
            assert!(ends < 60 && level[..ends].iter().all(|at| r.lines[*at].depth == 0), "{ends}");
            // One of the calls is the attack, and in that is the damage.
            let into = |from: &[usize], what: usize| {
                let found: Vec<usize> = from.iter().copied().filter(|at| r.has_inside(*at)).collect();
                *found.iter().find(|at| r.lines[**at + 1].ip == game.at[what]).expect("it was called")
            };
            let attack = into(&level[..ends], ATTACK);
            let inside: Vec<usize> = (attack + 1..r.end_of(attack)).collect();
            let damage = into(&inside, APPLY_DAMAGE);
            assert_eq!((r.lines[damage].depth, r.lines[damage + 1].depth), (1, 2));
            assert_eq!(r.around(damage + 1), [damage as u32, attack as u32]);
            // It comes back right after the call, with its stack as it was.
            for call in [attack, damage] {
                let (call, back) = (call, r.end_of(call));
                assert_eq!(r.lines[back].ip, r.instruction(call).next_ip());
                assert_eq!(r.lines[back].registers[4], r.lines[call].registers[4]);
            }
            // The hit itself: 12.5 * 1.5 - 6 * 0.25 + 3, unless the rat got up again.
            let hits = (damage..r.end_of(damage)).filter_map(|at| r.lines[at].used);
            let hit = hits.into_iter().find(|used| used.address == game.at[RAT] && used.does.writes).unwrap();
            let [before, after] = [hit.before, hit.after].map(|v| f32::from_bits(v.unwrap() as u32));
            assert!((before - after - 20.25).abs() < 0.01, "{before} {after}");
            // Its next round is in there too: after sleeping, which is Windows' own and left out.
            assert!(r.lines[1..].iter().any(|l| l.ip == game.at[UPDATE_BATTLE]));
            let modules = game.process.modules().unwrap();
            let is_windows = |ip: u64| modules.iter().any(|m| m.is_system() && ip >= m.base && ip - m.base < m.size);
            assert!(!r.lines.iter().any(|l| is_windows(l.ip)));
        });
        // It fights on.
        let hp = |game: &Game| game.number(game.at[RAT]);
        let (old, end) = (hp(&game), Instant::now() + Duration::from_secs(20));
        while hp(&game) == old {
            assert!(Instant::now() < end, "the game stands still");
        }
        assert_eq!(game.child.try_wait().unwrap(), None);
        // Over calls, no line is further in.
        let plan = Plan { most: 60, into_calls: false, ..game.plan(UPDATE_BATTLE) };
        let (trace, _) = game.trace(plan);
        trace.read(|r| assert!(r.lines.iter().all(|l| l.depth <= 0) && r.lines.iter().any(|l| l.depth < 0)));
    });
}

#[test]
fn starts_and_ends_where_the_plan_says() {
    let mut game = hard(true);
    let condition = |text: &str| Some(Condition::parse(text, Arc::default(), 8).unwrap());
    let plan = Plan { start_if: condition("ecx == #17"), until: Some(game.at[LOCKS]), ..game.plan(WORK) };
    let (trace, end) = game.trace(Plan { most: 100_000, time: Duration::from_secs(30), ..plan });
    assert_eq!(end, End::There);
    trace.read(|r| {
        assert_eq!((r.lines[0].ip, r.lines[0].registers[1] as u32), (game.at[WORK], 17));
        assert_eq!(r.lines.last().unwrap().ip, game.at[LOCKS]);
        // From 17 up to 49.
        assert_eq!(r.lines.iter().filter(|l| l.ip == game.at[WORK]).count(), 33);
    });
    // Not in the other thread that gets there, as that is over soon.
    let long = |game: &Game| Plan { start_if: condition("ecx == #17"), ..game.plan(WORK) };
    let plan = Plan { until_if: condition("ecx == #20"), ..long(&game) };
    let (trace, end) = game.trace(Plan { most: 300_000, time: Duration::from_secs(30), ..plan });
    assert_eq!(end, End::There);
    trace.read(|r| assert_eq!(r.lines.last().unwrap().registers[1] as u32, 20));
    // Its time is up also while it waits.
    let (_, end) = game.trace(Plan { most: 300_000, time: Duration::from_millis(100), ..long(&game) });
    assert_eq!(end, End::Time);
    game.runs_on();
    // Nobody gets there: it waits until the user has enough.
    let nowhere = game.watcher().trace(game.plan(WORK_DONE)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((nowhere.state(), nowhere.count()), (State::Waits, 0));
    nowhere.cancel();
    assert_eq!(done(&nowhere), End::Cancelled);
    assert!(game.watcher().is_idle(), "nothing is left");
    game.runs_on();
}

/// Locks that the other thread has, flags on the stack, calls from Windows, exceptions: with places of the processor
/// and with breakpoints in the code.
#[test]
fn hard_code_is_recorded_and_runs_on() {
    for (is_64, crowded) in [(true, false), (false, false), (true, true), (false, true)] {
        let what = format!("64 bit: {is_64}, in the code: {crowded}");
        let mut game = hard(is_64);
        if crowded {
            game.crowd();
        }
        // The game itself checks its flags. It ends where that raises an exception on purpose. The VEH debugger
        // does not hear of exceptions, and records on.
        let most = if METHOD.get() == Method::Veh { 3000 } else { 50_000 };
        let (trace, end) = game.trace(Plan { most, ..game.plan(ROUND) });
        if METHOD.get() == Method::Windows {
            assert_eq!(end, End::Raised(0xC000_001D), "{what}");
            trace.read(|r| {
                assert!(r.lines.iter().any(|l| l.ip == game.at[LOCKS]), "{what}");
                let last = r.lines.last().unwrap();
                assert_eq!(last.ip, game.at[FAILS] + 1, "{what}");
                let copies = (0..r.lines.len()).filter(|at| r.instruction(*at).has_rep_prefix());
                assert_eq!(copies.count(), 1, "one line, however often it repeats itself, {what}");
            });
        }
        game.runs_on();
        // Called by Windows. Without tables, as in 32 bit, nobody can tell where that leads.
        let (trace, end) = game.trace(Plan { most: 2000, ..game.plan(CALLED_BACK) });
        match is_64 {
            true => trace.read(|r| {
                let back = r.lines.iter().find(|l| l.depth < 0).unwrap().ip;
                assert!(back > game.at[CALLS_BACK] && back - game.at[CALLS_BACK] < 200, "{back:X}, {what}");
            }),
            false => assert_eq!(end, End::Left, "{what}"),
        }
        game.runs_on();
        if METHOD.get() == Method::Windows {
            // This thread is over soon.
            let (_, end) = game.trace(Plan { most: 100_000, ..game.plan(SHORT) });
            assert!([End::Left, End::ThreadEnded].contains(&end), "{end:?}, {what}");
            game.runs_on();
        }
    }
}

#[test]
fn stays_inside_its_module() {
    let mut game = hard(true);
    let (trace, _) = game.trace(Plan { most: 3000, stays: true, into_windows: true, ..game.plan(LOCKS) });
    let modules = game.process.modules().unwrap();
    let home = modules.iter().find(|m| game.at[LOCKS] >= m.base && game.at[LOCKS] - m.base < m.size).unwrap();
    trace.read(|r| assert!(r.lines.iter().all(|l| l.ip >= home.base && l.ip - home.base < home.size)));
    // And into Windows when asked to.
    let (trace, _) = game.trace(Plan { most: 3000, into_windows: true, ..game.plan(CALLS_BACK) });
    trace.read(|r| assert!(r.lines.iter().any(|l| l.ip < home.base || l.ip - home.base >= home.size)));
    game.runs_on();
}

/// The game stands at a breakpoint, comes to one, or is to stop.
#[test]
fn goes_together_with_breakpoints() {
    for kind in [Kind::Hardware, Kind::Software] {
        let mut game = hard(true);
        let mut point = Watch::stop_at(game.at[ROUND], 1, Access::Code, 8);
        point.set_wish(kind);
        game.watcher().add(&point).unwrap();
        let stop = |game: &Game, after: u64| {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                match game.watcher().flow() {
                    Flow::Stopped(stop) if stop.id > after => return stop,
                    _ => assert!(Instant::now() < end, "never stopped"),
                }
            }
        };
        let first = stop(&game, 0);
        // From right there on, not from the next time.
        let (trace, end) = game.trace(Plan { most: 100, ..game.plan(ROUND) });
        assert_eq!((end, trace.count()), (End::Full, 100));
        trace.read(|r| assert_eq!(r.lines[0].registers, first.moment.registers));
        let second = stop(&game, first.id);
        assert_eq!((second.why, second.moment.ip), (Why::Breakpoint, game.at[ROUND]));
        // The breakpoint in the way ends it, and the game stops there. Set while the game stands, or it may be past it.
        let old = std::mem::replace(&mut point, Watch::stop_at(game.at[LOCKS], 1, Access::Code, 8));
        point.set_wish(kind);
        game.watcher().add(&point).unwrap();
        let from = game.watcher().trace(Plan { most: 100_000, ..game.plan(ROUND) }).unwrap();
        game.watcher().remove(&old);
        assert_eq!(done(&from), End::Stopped);
        let third = stop(&game, second.id);
        assert_eq!((third.why, third.moment.ip), (Why::Breakpoint, game.at[LOCKS]));
        game.watcher().remove(&point);
        game.watcher().go();
        game.runs_on();
        // Not in the thread that is over soon.
        let long = Condition::parse("ecx == #17", Arc::default(), 8).unwrap();
        let plan = Plan { most: 300_000, start_if: Some(long), ..game.plan(WORK) };
        let paused = game.watcher().trace(plan).unwrap();
        while paused.count() < 10 {
            rest();
        }
        game.watcher().pause();
        assert_eq!(done(&paused), End::Stopped);
        stop(&game, third.id);
        game.watcher().go();
        game.runs_on();
    }
}

/// A report that nobody answers or a mark left in the flags would each end the game.
#[test]
fn lets_go_at_any_moment() {
    at_once([(true, 0..30), (true, 30..60), (false, 0..30), (false, 30..60)], |(is_64, rounds)| {
        let mut game = hard(is_64);
        for round in rounds {
            if round % 3 == 0 && round % 2 == 0 {
                game.crowd();
            }
            // The VEH debugger looks for new threads now and then, and may never meet one that is over at once.
            let short = if METHOD.get() == Method::Veh { WORK } else { SHORT };
            let from = [WORK, ROUND, LOCKS, short][round % 4];
            let trace = game.watcher().trace(Plan { most: 300_000, ..game.plan(from) }).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            while round % 5 != 0 && trace.count() == 0 {
                rest();
                assert!(
                    Instant::now() < end,
                    "it never starts: round {round}, 64 bit {is_64}, {:?}",
                    game.watcher().take_problem()
                );
            }
            std::thread::sleep(Duration::from_micros(500 * (round as u64 % 7)));
            if round % 3 == 0 {
                trace.cancel();
            } else {
                game.watcher = None;
            }
            done(&trace);
            game.runs_on();
            if game.watcher.is_none() {
                game.watcher = Some(debugger(game.process.clone()));
            }
        }
        // The game closes in the middle of it.
        let trace = game.watcher().trace(Plan { most: 300_000, ..game.plan(WORK) }).unwrap();
        while trace.count() < 100 {
            rest();
        }
        game.child.kill().unwrap();
        // Its threads end first.
        let end = done(&trace);
        assert!([End::GameEnded, End::ThreadEnded].contains(&end), "{end:?}");
        assert!(trace.count() >= 100);
        let end = Instant::now() + Duration::from_secs(10);
        while game.watcher().is_running() {
            assert!(Instant::now() < end, "it does not notice that the game is over");
            std::thread::sleep(Duration::from_millis(1));
        }
    });
}

/// While a program handles an exception, Windows keeps the places that the processor watches, and puts them back
/// afterwards: new ones would be gone, and old ones back with no debugger left to report to.
#[test]
fn an_exception_does_not_undo_what_is_watched() {
    in_both(|is_64| {
        let mut game = hard(is_64);
        for round in 0..12u64 {
            let before = game.number(game.at[SLOW_DONE]);
            while game.number(game.at[SLOW_DONE]) == before {
                rest();
            }
            // Its handler takes 40 ms.
            std::thread::sleep(Duration::from_millis(5 + round));
            let (_, end) = game.trace(Plan { most: 1, ..game.plan(FAILS_SLOWLY) });
            assert_eq!(end, End::Full);
            let point = Watch::stop_at(game.at[FAILS_SLOWLY], 1, Access::Code, 8);
            point.set_condition(Some(Condition::parse("1 == 2", Arc::default(), 8).unwrap()));
            game.watcher().add(&point).unwrap();
            std::thread::sleep(Duration::from_millis(100 + 7 * round));
            game.watcher = None;
            let before = game.number(game.at[SLOW_DONE]);
            let end = Instant::now() + Duration::from_secs(10);
            while game.number(game.at[SLOW_DONE]) < before + 3 {
                assert_eq!(game.child.try_wait().unwrap(), None, "the game has ended in round {round}");
                assert!(Instant::now() < end, "the game stands still");
            }
            game.watcher = Some(debugger(game.process.clone()));
        }
    });
}

#[test]
fn a_fight_is_recorded_under_the_veh_debugger() {
    veh(a_fight_is_recorded_with_its_calls_folded);
}

#[test]
fn plans_hold_under_the_veh_debugger() {
    veh(starts_and_ends_where_the_plan_says);
    veh(stays_inside_its_module);
}

#[test]
fn hard_code_runs_on_under_the_veh_debugger() {
    veh(hard_code_is_recorded_and_runs_on);
}

#[test]
fn goes_with_breakpoints_under_the_veh_debugger() {
    veh(goes_together_with_breakpoints);
}

#[test]
fn lets_go_under_the_veh_debugger() {
    veh(lets_go_at_any_moment);
}

/// One thread gets there in each round, and it handles an exception in each: a place that is set meanwhile must stay.
#[test]
fn no_thread_loses_its_place_under_the_veh_debugger() {
    METHOD.set(Method::Veh);
    in_both(|is_64| {
        let mut game = hard(is_64);
        for round in 0..60 {
            let point = Watch::stop_at(game.at[ROUND], 1, Access::Code, 8);
            point.set_condition(Some(Condition::parse("1 == 2", Arc::default(), 8).unwrap()));
            std::thread::sleep(Duration::from_micros(700 * (round % 9)));
            game.watcher().add(&point).unwrap();
            let (rounds, end) = (game.number(game.at[ROUNDS]), Instant::now() + Duration::from_secs(2));
            while point.hits().is_empty() {
                let more = game.number(game.at[ROUNDS]).wrapping_sub(rounds);
                assert!(Instant::now() < end, "round {round}, 64 bit {is_64}: {more} rounds unseen");
                std::thread::sleep(Duration::from_millis(1));
            }
            game.watcher = None;
            game.watcher = Some(debugger(game.process.clone()));
        }
    });
}

/// Not a test of right or wrong. `cargo test --test trace -- --ignored --nocapture`, with
/// `--config profile.dev.package.scry-core.opt-level=3` as in the app.
#[test]
#[ignore]
fn how_fast() {
    for is_64 in [true, false] {
        let game = hard(is_64);
        for (name, into_calls) in [("into calls", true), ("over calls", false)] {
            let (trace, end) = game.trace(Plan { most: 50_000, into_calls, ..game.plan(WORK) });
            let (count, took) = (trace.count(), trace.took().as_secs_f64());
            println!(
                "64 bit: {is_64}, {name}: {count} lines in {took:.2} s, {:.0} a second, {end:?}",
                count as f64 / took
            );
        }
    }
}

/// Windows notes the registers for the game's handler before the debugger hears of the exception. So the mark for a
/// step is among them, and comes back when the handler is done: here 40 ms later, with the debugger gone.
#[test]
fn a_step_that_fails_leaves_no_mark() {
    at_once([(Method::Windows, true), (Method::Windows, false), (Method::Veh, true), (Method::Veh, false)], |case| {
        METHOD.set(case.0);
        let mut game = hard(case.1);
        // Under the VEH debugger a thread that is nearly always at this may miss a new place.
        let (from, count) = match case.0 {
            Method::Windows => (FAILS_SLOWLY, SLOW_DONE),
            Method::Veh => (FAILS, ROUNDS),
        };
        for round in 0..30 {
            let trace = game.watcher().trace(game.plan(from)).unwrap();
            let late = Instant::now() + Duration::from_secs(20);
            // The second line is the one that fails.
            while trace.count() < 2 {
                assert!(Instant::now() < late, "it is not recorded: {case:?}");
                rest();
            }
            std::thread::sleep(Duration::from_millis(round));
            game.watcher = None;
            let before = game.number(game.at[count]);
            let late = Instant::now() + Duration::from_secs(20);
            while game.number(game.at[count]) < before + 2 {
                assert!(Instant::now() < late, "the game stands still: {case:?}");
                rest();
            }
            game.watcher = Some(debugger(game.process.clone()));
        }
    });
}
