//! Breakpoints and steps, in a second copy of this test program: nobody can debug themselves.

use scry_core::Memory;
use scry_core::code::{Disassembler, Line};
use scry_core::condition::Condition;
use scry_core::moment::FloatRegister;
use scry_core::process::{Module, Process};
use scry_core::watch::{Access, Flow, INSTRUCTION, Kind, Method, SLOTS, Step, Stop, Watch, Watcher, Why};
use std::cell::Cell;
use std::hint::black_box;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod made;

#[inline(never)]
extern "C" fn inner(place: *mut u32) -> u32 {
    unsafe {
        let old = std::ptr::read_volatile(place);
        std::ptr::write_volatile(place, old.wrapping_add(1));
        old
    }
}

#[inline(never)]
extern "C" fn outer(place: *mut u32) -> u32 {
    let a = black_box(inner(black_box(place)));
    let b = black_box(inner(black_box(place)));
    a.wrapping_add(b)
}

/// Not a test: the game that the others stop. Two threads, each with a number of its own.
#[test]
#[ignore]
fn game() {
    let places: &'static mut [u32; 64] = Box::leak(Box::new([0; 64]));
    let at = &raw mut places[0] as usize;
    println!("\nplace {at:X} {:X} {:X}", outer as *const () as u64, inner as *const () as u64);
    let end = Instant::now() + Duration::from_secs(60);
    let work = move |n: usize| {
        while Instant::now() < end {
            black_box(outer((at + 128 * n) as *mut u32));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    std::thread::spawn(move || work(1));
    work(0);
}

thread_local!(static METHOD: Cell<Method> = const { Cell::new(Method::Windows) });

fn debugger(process: Arc<Process>) -> Watcher {
    Watcher::start_with(process, METHOD.get()).unwrap()
}

/// The same test with the VEH debugger.
fn veh(test: impl FnOnce()) {
    METHOD.set(Method::Veh);
    test();
}

/// Not a test: one thread that gets to `inner` as often as it can.
#[test]
#[ignore]
fn busy_game() {
    let places: &'static mut [u32; 64] = Box::leak(Box::new([0; 64]));
    println!("\nplace {:X} {:X} {:X}", &raw mut places[0] as u64, outer as *const () as u64, inner as *const () as u64);
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        for _ in 0..100 {
            black_box(outer(&raw mut places[0]));
        }
    }
}

struct Game(Child);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Game {
    fn goes_on(&mut self) {
        assert_eq!(self.0.try_wait().unwrap(), None, "the game goes on");
    }
}

struct Setup {
    // First: a game that is stopped cannot end before its debugger lets go.
    watcher: Watcher,
    game: Game,
    process: Arc<Process>,
    place: u64,
    outer: u64,
    inner: u64,
}

fn spawn(command: &mut Command) -> (Game, Vec<u64>) {
    let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.map_while(Result::ok).find_map(|l| l.strip_prefix("place ").map(String::from)).unwrap();
    let numbers = line.split_whitespace().map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
    (Game(child), numbers)
}

/// With `crowded` other watches have taken all places of the processor, so breakpoints go into the code.
fn start_with(crowded: bool) -> Setup {
    let t = start();
    for n in 0..if crowded { SLOTS as u64 } else { 0 } {
        t.watcher.add(&Watch::new(t.place + 0xe0 + 4 * n, 4, Access::Any, 8)).unwrap();
    }
    t
}

fn start() -> Setup {
    start_game("game")
}

fn start_game(name: &str) -> Setup {
    let mut command = Command::new(std::env::current_exe().unwrap());
    let (game, at) = spawn(command.args([name, "--exact", "--ignored", "--nocapture"]));
    let process = Arc::new(Process::open(game.0.id()).unwrap());
    let watcher = debugger(process.clone());
    Setup { game, process, watcher, place: at[0], outer: at[1], inner: at[2] }
}

#[track_caller]
fn next_stop(watcher: &Watcher, after: u64) -> Stop {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        match watcher.flow() {
            Flow::Stopped(stop) if stop.id > after => return stop,
            _ => assert!(Instant::now() < end, "never stopped, {:?}", watcher.take_problem()),
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

impl Setup {
    fn breakpoint(&self, address: u64) -> Arc<Watch> {
        let new = Watch::stop_at(address, 1, Access::Code, 8);
        self.watcher.add(&new).unwrap();
        new
    }

    fn number(&self, thread: u64) -> u32 {
        let raw = self.process.read_vec(self.place + 128 * thread, 4).unwrap();
        u32::from_le_bytes(raw.try_into().unwrap())
    }

    fn line(&self, address: u64) -> Line {
        Disassembler::new(true, Default::default()).lines(&*self.process, address, 1).remove(0)
    }

    fn text(&self, address: u64) -> String {
        self.line(address).text()
    }

    fn step(&self, from: &Stop, step: Step) -> Stop {
        self.watcher.step(step);
        let to = next_stop(&self.watcher, from.id);
        assert_eq!((to.why, to.moment.thread), (Why::Step, from.moment.thread), "a step keeps to its thread");
        to
    }

    /// The game does something again.
    fn moves(&mut self) {
        let before = self.number(0);
        let end = Instant::now() + Duration::from_secs(20);
        while self.number(0) < before + 5 {
            assert!(Instant::now() < end, "the game stands still");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.game.goes_on();
    }
}

#[test]
fn a_breakpoint_stops_everything_until_told_to_go_on() {
    stops_everything(false);
}

#[test]
fn a_breakpoint_in_the_code_stops_everything_too() {
    stops_everything(true);
}

fn stops_everything(crowded: bool) {
    let mut t = start_with(crowded);
    let point = t.breakpoint(t.outer);
    let mut stop = next_stop(&t.watcher, 0);
    for _ in 0..50 {
        assert_eq!((stop.why, stop.moment.ip), (Why::Breakpoint, t.outer));
        assert!(stop.moment.is_before && stop.moment.stack.len() > 64);
        let before = (t.number(0), t.number(1));
        std::thread::sleep(Duration::from_millis(4));
        assert_eq!((t.number(0), t.number(1)), before, "all threads stand still");
        t.watcher.go();
        stop = next_stop(&t.watcher, stop.id);
    }
    assert_eq!(point.count(), 51);
    // Turned off while the game is stopped there, it stays stopped.
    t.watcher.remove(&point);
    std::thread::sleep(Duration::from_millis(50));
    assert!(matches!(t.watcher.flow(), Flow::Stopped(_)));
    assert_eq!(point.kind() == Kind::Software, crowded);
    t.watcher.go();
    t.moves();
    assert!(matches!(t.watcher.flow(), Flow::Runs));
}

#[test]
fn steps_go_into_over_and_out_of_calls() {
    steps_go_everywhere(false);
}

#[test]
fn steps_go_everywhere_with_breakpoints_in_the_code() {
    steps_go_everywhere(true);
}

fn steps_go_everywhere(crowded: bool) {
    let mut t = start_with(crowded);
    let point = t.breakpoint(t.outer);
    let mut stop = next_stop(&t.watcher, 0);
    for round in 0..15 {
        let top = stop.moment.stack_at();
        // Debug builds call black_box too.
        let to_call = |mut stop: Stop| {
            while t.line(stop.moment.ip).target != Some(t.inner) {
                stop = t.step(&stop, Step::Over);
            }
            stop
        };
        let call = to_call(stop);
        // Whose number it is, by the first argument.
        let thread = (call.moment.registers[1] - t.place) / 128;
        let old = t.number(thread);
        let inside = t.step(&call, Step::Into);
        assert_eq!((inside.moment.ip, t.number(thread)), (t.inner, old));
        let further = t.step(&inside, Step::Into);
        let back = t.step(&further, Step::Out);
        assert_eq!((back.moment.stack_at(), t.number(thread)), (call.moment.stack_at(), old + 1));
        let call = to_call(back);
        let after = t.step(&call, Step::Over);
        assert_eq!((after.moment.stack_at(), t.number(thread)), (call.moment.stack_at(), old + 2));
        assert!(after.moment.ip > call.moment.ip && after.moment.ip - call.moment.ip < 8);
        let caller = t.step(&after, Step::Out);
        assert_eq!(caller.moment.stack_at(), top + 8, "round {round}");
        t.watcher.go();
        stop = next_stop(&t.watcher, caller.id);
        assert_eq!((stop.why, stop.moment.ip), (Why::Breakpoint, t.outer));
    }
    // What is reached by a step counts as reached, and does not stop the game twice.
    let inner = t.breakpoint(t.inner);
    while stop.moment.ip != t.inner {
        t.watcher.step(Step::Into);
        stop = next_stop(&t.watcher, stop.id);
    }
    // The other thread may have passed it meanwhile.
    assert!(stop.why == Why::Breakpoint && inner.count() > 0);
    let next = t.step(&stop, Step::Over);
    assert!(next.moment.ip > t.inner);
    t.watcher.remove(&inner);
    t.watcher.remove(&point);
    t.watcher.go();
    t.moves();
}

/// Our own reads and writes see the code as it should be, and it is that again afterwards.
#[test]
fn a_breakpoint_in_the_code_is_hidden_and_leaves_nothing_behind() {
    let mut t = start_with(true);
    let plain = Process::open(t.game.0.id()).unwrap();
    let code = |p: &Process| p.read_vec(t.inner - 2, 8).unwrap();
    let old = code(&plain);
    let point = t.breakpoint(t.inner);
    let stop = next_stop(&t.watcher, 0);
    assert_eq!((code(&plain)[2], code(&t.process)), (0xcc, old.clone()));
    // Written over, it stays a breakpoint; what was written is there once it is gone.
    t.process.write(t.inner - 2, &old).unwrap();
    assert_eq!((code(&plain)[2], code(&t.process)), (0xcc, old.clone()));
    // Something longer that starts before it, as a script does: it may not end up in the middle of that.
    let jump = [0xe9, 1, 2, 3, 4];
    t.process.write(t.inner - 2, &jump).unwrap();
    assert_eq!((&code(&plain)[..5], &code(&t.process)[..5]), (&jump[..], &jump[..]));
    t.process.write(t.inner - 2, &old).unwrap();
    assert_eq!((code(&plain)[2], code(&t.process)), (0xcc, old.clone()));
    t.watcher.go();
    let stop = next_stop(&t.watcher, stop.id);
    assert_eq!((stop.why, stop.moment.ip), (Why::Breakpoint, t.inner));
    t.watcher.remove(&point);
    t.watcher.go();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(code(&plain), old);
    t.moves();
}

/// Two threads run into it all the time, none may get past it uncounted.
#[test]
fn no_thread_slips_past_a_breakpoint_in_the_code() {
    let mut t = start_with(true);
    t.watcher.run_to(t.outer);
    let stop = next_stop(&t.watcher, 0);
    let point = t.breakpoint(t.inner);
    point.set_condition(Some(Condition::parse("rcx == 1", Arc::default(), 8).unwrap()));
    let before = t.number(0) + t.number(1);
    t.watcher.go();
    std::thread::sleep(Duration::from_millis(1500));
    t.watcher.pause();
    next_stop(&t.watcher, stop.id);
    let (runs, count) = ((t.number(0) + t.number(1) - before) as i64, point.count() as i64);
    // Each thread may have been inside at either end.
    assert!(runs > 100 && (runs - count).abs() <= 2, "{runs} {count}");
    t.watcher.remove(&point);
    t.watcher.go();
    t.moves();
}

/// The only thread is nearly always about to report a breakpoint, or on its way past it. That report has to do as
/// the one that the pause waits for: there may never be another reason to stop.
#[test]
fn a_pause_is_not_lost_at_a_breakpoint_in_the_code() {
    let mut t = start_game("busy_game");
    let point = Watch::stop_at(t.inner, 1, Access::Code, 8);
    point.set_wish(Kind::Software);
    point.set_condition(Some(Condition::parse("rcx == 1", Arc::default(), 8).unwrap()));
    t.watcher.add(&point).unwrap();
    let mut last = 0;
    for _ in 0..200 {
        t.watcher.pause();
        let stop = next_stop(&t.watcher, last);
        assert_eq!(stop.why, Why::Pause);
        last = stop.id;
        t.watcher.go();
        std::thread::sleep(Duration::from_micros(300));
    }
    t.watcher.remove(&point);
    t.moves();
}

/// Watching what an instruction uses works from the code too, and it can change places while the game runs.
#[test]
fn a_watched_instruction_can_be_either_kind() {
    let mut t = start_with(true);
    let mut at = t.inner;
    while !t.text(at).contains('[') {
        at += t.line(at).bytes.len() as u64;
    }
    let watch = Watch::new(at, 1, Access::Code, 8);
    t.watcher.add(&watch).unwrap();
    assert_eq!((watch.kind(), t.watcher.used()), (Kind::Software, SLOTS));
    let grows = |watch: &Watch| {
        let (before, end) = (watch.count(), Instant::now() + Duration::from_secs(10));
        // One place for each thread.
        while watch.count() < before + 20 || watch.found() < 2 {
            assert!(Instant::now() < end, "it finds nothing as {:?}", watch.kind());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    grows(&watch);
    assert_eq!(watch.found(), 2);

    assert!(t.watcher.set_kind(&watch, Kind::Hardware).is_err(), "all places are taken");
    assert_eq!(watch.kind(), Kind::Software);
    let other = t.watcher.placed()[0].clone().unwrap();
    t.watcher.remove(&other);
    t.watcher.set_kind(&watch, Kind::Hardware).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let plain = Process::open(t.game.0.id()).unwrap();
    assert_ne!(plain.read_vec(at, 1).unwrap()[0], 0xcc, "the code is as it was");
    assert!(t.watcher.placed().iter().flatten().any(|w| Arc::ptr_eq(w, &watch)));
    grows(&watch);
    t.watcher.set_kind(&watch, Kind::Software).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // It is out for a moment whenever a thread goes past it, which was a fifth of the time here.
    let is_there = || plain.read_vec(at, 1).unwrap()[0] == 0xcc;
    let end = Instant::now() + Duration::from_secs(10);
    while !is_there() {
        assert!(Instant::now() < end, "it is not in the code");
    }
    assert_eq!(t.watcher.used(), SLOTS - 1);
    grows(&watch);

    // It can change while it is off, and starts as that.
    for kind in [Kind::Hardware, Kind::Software] {
        t.watcher.remove(&watch);
        t.watcher.set_kind(&watch, kind).unwrap();
        assert_eq!((watch.is_running(), watch.kind()), (false, kind));
        t.watcher.add(&watch).unwrap();
        assert_eq!((watch.is_running(), watch.kind()), (true, kind));
        grows(&watch);
    }

    // With room to spare a new one takes a place.
    let point = t.breakpoint(t.outer);
    assert_eq!(point.kind(), Kind::Hardware);
    t.watcher.remove(&point);
    t.watcher.remove(&watch);
    t.watcher.go();
    std::thread::sleep(Duration::from_millis(100));
    assert_ne!(plain.read_vec(at, 1).unwrap()[0], 0xcc);
    t.moves();
}

#[test]
fn a_condition_chooses_when_to_stop() {
    for crowded in [false, true] {
        let mut t = start_with(crowded);
        let point = Watch::stop_at(t.inner, 1, Access::Code, 8);
        let only_if = |text: &str| point.set_condition(Some(Condition::parse(text, Arc::default(), 8).unwrap()));
        only_if("rcx == 1");
        t.watcher.add(&point).unwrap();
        // Far enough ahead for the condition to be there in time, also on a busy computer.
        let wanted = t.number(1) + 200;
        only_if(&format!("rcx == {:X} and dword [rcx] >= {wanted:X}", t.place + 128));
        let stop = next_stop(&t.watcher, 0);
        assert_eq!(stop.moment.registers[1], t.place + 128);
        assert!(t.number(1) >= wanted && point.count() > 1, "{} {}", t.number(1), point.count());
        t.watcher.remove(&point);
        t.watcher.go();
        t.moves();
    }
}

#[test]
fn pauses_and_changes_registers() {
    let mut t = start();
    let mut last = 0;
    for _ in 0..40 {
        t.watcher.pause();
        let stop = next_stop(&t.watcher, last);
        assert_eq!(stop.why, Why::Pause);
        last = stop.id;
        t.watcher.go();
    }
    t.moves();
    let point = t.breakpoint(t.inner);
    let stop = next_stop(&t.watcher, last);
    // The other thread's number is counted up instead.
    let (own, other) = (stop.moment.registers[1], 2 * t.place + 128 - stop.moment.registers[1]);
    let numbers = |t: &Setup| (t.number((own - t.place) / 128), t.number((other - t.place) / 128));
    let before = numbers(&t);
    t.watcher.set_register(1, other);
    let end = Instant::now() + Duration::from_secs(5);
    while !matches!(t.watcher.flow(), Flow::Stopped(s) if s.id == stop.id && s.moment.registers[1] == other) {
        assert!(Instant::now() < end);
    }
    t.watcher.remove(&point);
    let mut stop = stop;
    while t.line(stop.moment.ip).tokens[0].1 != "ret" {
        stop = t.step(&stop, Step::Over);
    }
    let after = numbers(&t);
    assert!(after.0 <= before.0 + 1 && after.1 > before.1, "{before:?} {after:?}");
    // Back to the start of the function: all of it runs once more.
    t.watcher.set_register(INSTRUCTION, t.inner);
    t.watcher.step(Step::Into);
    stop = next_stop(&t.watcher, stop.id);
    assert!(stop.moment.ip > t.inner && stop.moment.ip - t.inner < 16, "{:X}", stop.moment.ip);
    t.watcher.go();
    t.game.goes_on();
}

#[test]
fn changes_float_registers() {
    let mut t = start();
    let point = t.breakpoint(t.inner);
    let stop = next_stop(&t.watcher, 0);
    let value = std::array::from_fn(|i| i as u8 + 1);
    t.watcher.set_float(FloatRegister::Xmm(5), value);
    let end = Instant::now() + Duration::from_secs(5);
    while !matches!(t.watcher.flow(), Flow::Stopped(s) if s.id == stop.id && s.moment.vectors[5] == value) {
        assert!(Instant::now() < end);
    }
    // Read back from the thread at its next stop, not from what was noted.
    let next = t.step(&stop, Step::Into);
    assert_eq!(next.moment.vectors[5], value);
    assert_eq!(next.moment.registers[1], stop.moment.registers[1]);
    t.watcher.remove(&point);
    t.watcher.go();
    t.moves();
}

#[test]
fn runs_to_a_line_and_stops_at_a_change() {
    let mut t = start();
    t.watcher.run_to(t.inner);
    let stop = next_stop(&t.watcher, 0);
    assert_eq!((stop.why, stop.moment.ip, t.watcher.used()), (Why::Step, t.inner, 0));
    let writes = Watch::stop_at(t.place, 4, Access::Writes, 8);
    t.watcher.add(&writes).unwrap();
    let before = t.number(0);
    t.watcher.go();
    let stop = next_stop(&t.watcher, stop.id);
    let Why::Used(Some(by)) = stop.why else { panic!("{:?}", stop.why) };
    assert!(by >= t.inner && by < stop.moment.ip && t.text(by).contains('['));
    assert_eq!(t.number(0), before + 1, "right after it");
    t.watcher.remove(&writes);
    t.watcher.go();
    t.moves();
}

/// A report that nobody answers, a watch or a step left over would each end the game.
#[test]
fn lets_go_at_any_moment() {
    let Setup { mut game, process, watcher, place, outer, inner } = start();
    drop(watcher);
    for round in 0..60 {
        let watcher = debugger(process.clone());
        for n in 0..if round % 4 < 2 { SLOTS as u64 } else { 0 } {
            watcher.add(&Watch::new(place + 0xe0 + 4 * n, 4, Access::Any, 8)).unwrap();
        }
        let point = Watch::stop_at(if round % 2 == 0 { outer } else { inner }, 1, Access::Code, 8);
        watcher.add(&point).unwrap();
        if round % 3 != 0 {
            let stop = next_stop(&watcher, 0);
            if round % 3 == 1 {
                watcher.step([Step::Into, Step::Over, Step::Out][round / 3 % 3]);
                if round % 4 < 2 {
                    next_stop(&watcher, stop.id);
                }
            }
        }
        if round % 7 == 0 {
            watcher.pause();
        }
        if round % 5 == 0 {
            watcher.remove(&point);
        }
        drop(watcher);
        assert!(!point.is_running());
        std::thread::sleep(Duration::from_millis(10));
        game.goes_on();
    }
    let watcher = debugger(process.clone());
    Setup { game, process, watcher, place, outer, inner }.moves();
}

/// No tables say where its functions return to, and it goes through Windows' 64-bit side all the time. Not a program of
/// .NET: that calls things that never return, and a step over one of those does not end.
#[test]
fn a_32_bit_game_stops_and_steps_too() {
    steps_in_32_bits(false);
}

#[test]
fn a_32_bit_game_steps_with_breakpoints_in_the_code() {
    steps_in_32_bits(true);
}

fn steps_in_32_bits(crowded: bool) {
    let (mut game, at) = spawn(&mut Command::new(made::program("examples/waits.rs", false)));
    let process = Arc::new(Process::open(game.0.id()).unwrap());
    let watcher = debugger(process.clone());
    if crowded {
        for n in 1..SLOTS as u64 {
            watcher.add(&Watch::new(at[0] + 16 * n, 1, Access::Any, 4)).unwrap();
        }
    }
    let writes = Watch::stop_at(at[0], 4, Access::Writes, 4);
    watcher.add(&writes).unwrap();
    let mut stop = next_stop(&watcher, 0);
    assert!(matches!(stop.why, Why::Used(Some(_))), "{:?}", stop.why);
    watcher.remove(&writes);
    if crowded {
        watcher.add(&Watch::new(at[0] + 64, 1, Access::Any, 4)).unwrap();
    }
    let thread = stop.moment.thread;
    let value = std::array::from_fn(|i| i as u8 + 1);
    watcher.set_float(FloatRegister::Xmm(2), value);
    let end = Instant::now() + Duration::from_secs(5);
    while !matches!(watcher.flow(), Flow::Stopped(s) if s.moment.vectors[2] == value) {
        assert!(Instant::now() < end);
    }
    watcher.step(Step::Into);
    stop = next_stop(&watcher, stop.id);
    assert_eq!(stop.moment.vectors[2], value, "read back from the thread");
    for n in 0..600 {
        watcher.step(if n % 3 == 0 { Step::Into } else { Step::Over });
        stop = next_stop(&watcher, stop.id);
        assert_eq!(stop.moment.thread, thread);
    }
    watcher.run_to(at[1]);
    stop = next_stop(&watcher, stop.id);
    let top = stop.moment.stack_at();
    watcher.step(Step::Out);
    stop = next_stop(&watcher, stop.id);
    assert!(stop.moment.stack_at() > top);
    // Into Windows and back: the last code on this side before a call to the kernel.
    let modules = process.modules().unwrap();
    let ours = |m: &&Module| m.name.eq_ignore_ascii_case("ntdll.dll") && m.base < 1 << 32;
    let ntdll: Vec<Module> = modules.iter().filter(ours).cloned().collect();
    let sleep = scry_core::exports::find(&*process, &ntdll, "NtDelayExecution");
    watcher.run_to(sleep.unwrap());
    stop = next_stop(&watcher, stop.id);
    let (top, mut highest) = (stop.moment.stack_at(), 0);
    for _ in 0..40 {
        watcher.step(Step::Into);
        stop = next_stop(&watcher, stop.id);
        assert!(process.is_alive());
        highest = highest.max(stop.moment.stack_at());
    }
    assert!(highest > top, "it came back out");
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    game.goes_on();
}

mod the_veh_debugger {
    use super::*;

    #[test]
    fn stops_everything_and_goes_on() {
        veh(|| stops_everything(false));
        veh(|| stops_everything(true));
    }

    #[test]
    fn steps() {
        veh(|| steps_go_everywhere(false));
    }

    #[test]
    fn steps_with_breakpoints_in_the_code() {
        veh(|| steps_go_everywhere(true));
    }

    #[test]
    fn hides_its_breakpoints_in_the_code() {
        veh(a_breakpoint_in_the_code_is_hidden_and_leaves_nothing_behind);
    }

    #[test]
    fn lets_no_thread_slip_past() {
        veh(no_thread_slips_past_a_breakpoint_in_the_code);
    }

    #[test]
    fn changes_floats() {
        veh(changes_float_registers);
    }

    #[test]
    fn watches_instructions_either_way() {
        veh(a_watched_instruction_can_be_either_kind);
    }

    #[test]
    fn stops_on_a_condition() {
        veh(a_condition_chooses_when_to_stop);
    }

    #[test]
    fn pauses_and_changes() {
        veh(pauses_and_changes_registers);
    }

    #[test]
    fn runs_to_lines_and_changes() {
        veh(runs_to_a_line_and_stops_at_a_change);
    }

    #[test]
    fn lets_go() {
        veh(lets_go_at_any_moment);
    }

    #[test]
    fn steps_in_32_bit_games() {
        veh(|| steps_in_32_bits(false));
        veh(|| steps_in_32_bits(true));
    }
}
