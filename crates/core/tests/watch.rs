//! Watches a second copy of this test program: nobody can debug themselves.

use scry_core::moment::explain;
use scry_core::process::Process;
use scry_core::watch::{Access, Flow, Hit, Kind, Method, SLOTS, Watch, Watcher};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[inline(never)]
fn poke(at: usize) {
    unsafe { std::ptr::write_volatile(std::hint::black_box(at) as *mut u32, 9) };
}

/// Not a test: what the others watch.
#[test]
#[ignore]
fn game() {
    let mut place = Box::new([7u32; 32]);
    let at = &raw mut place[0];
    println!("\nplace {:X}", at as u64);
    let end = Instant::now() + Duration::from_secs(60);
    let at = at as usize;
    while Instant::now() < end {
        // Also threads that start later are watched.
        let work = move || unsafe {
            let old = std::ptr::read_volatile(at as *const u32);
            std::hint::black_box(old);
            std::ptr::write_volatile(at as *mut u32, 5);
        };
        work();
        (16..19).for_each(|i| poke(at + 4 * i));
        std::thread::spawn(work).join().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSetInformationThread(thread: isize, class: u32, value: *const u8, len: u32) -> i32;
}

/// Not a test either: reads the place in a thread that keeps its reports from debuggers, in new threads that do so
/// too, and in one that does not.
#[test]
#[ignore]
fn hidden() {
    static PLACE: AtomicU64 = AtomicU64::new(7);
    // This thread, ThreadHideFromDebugger
    let hide = || assert_eq!(unsafe { NtSetInformationThread(-2, 17, std::ptr::null(), 0) }, 0);
    hide();
    println!("\nplace {:X}", PLACE.as_ptr() as u64);
    let end = Instant::now() + Duration::from_secs(60);
    let read = move || {
        std::hint::black_box(PLACE.load(Relaxed));
        std::thread::sleep(Duration::from_millis(2));
    };
    std::thread::spawn(move || {
        while Instant::now() < end {
            read();
        }
    });
    while Instant::now() < end {
        read();
        let new = move || {
            hide();
            read();
        };
        std::thread::spawn(new).join().unwrap();
    }
}

/// Not a test either: as in a game, many threads that read the same place all the time.
#[test]
#[ignore]
fn crowd() {
    static PLACE: AtomicU64 = AtomicU64::new(7);
    println!("\nplace {:X}", PLACE.as_ptr() as u64);
    let end = Instant::now() + Duration::from_secs(60);
    let read = move |rest: u32| {
        while Instant::now() < end {
            (0..50).for_each(|_| _ = std::hint::black_box(PLACE.load(Relaxed)));
            match rest {
                0 => std::thread::yield_now(),
                ms => std::thread::sleep(Duration::from_millis(ms as u64)),
            }
        }
    };
    let threads: Vec<_> = (0..60).map(|i| std::thread::spawn(move || read(i % 4))).collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
}

struct Game(Child, u64);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start() -> Game {
    start_as("game")
}

fn start_as(name: &str) -> Game {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args([name, "--exact", "--ignored", "--nocapture"]).stdout(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let place = lines.map_while(Result::ok).find_map(|l| l.strip_prefix("place ").map(String::from)).unwrap();
    Game(child, u64::from_str_radix(&place, 16).unwrap())
}

fn watcher(game: &Game) -> Watcher {
    Watcher::start(Arc::new(Process::open(game.0.id()).unwrap())).unwrap()
}

fn wait_for(watch: &Watch, count: u64) {
    let end = Instant::now() + Duration::from_secs(20);
    while watch.count() < count {
        assert!(Instant::now() < end, "only {} times", watch.count());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hits(game: &Game, access: Access) -> Vec<Hit> {
    let (watcher, watch) = (watcher(game), Watch::new(game.1, 4, access, 8));
    watcher.add(&watch).unwrap();
    wait_for(&watch, 40);
    drop(watcher);
    assert!(!watch.is_running());
    watch.hits()
}

#[test]
fn several_places_at_once_come_and_go() {
    let mut game = start();
    let watcher = watcher(&game);
    let new = |offset: u64, access| Watch::new(game.1 + offset, 4, access, 8);
    let (writes, reads, quiet, any) =
        (new(0, Access::Writes), new(0, Access::Reads), new(4, Access::Any), new(0, Access::Any));
    for watch in [&writes, &reads, &quiet, &any] {
        watcher.add(watch).unwrap();
    }
    assert_eq!(watcher.used(), SLOTS);
    assert!(watcher.add(&new(8, Access::Any)).is_err(), "there is no fifth");
    for watch in [&writes, &reads, &any] {
        wait_for(watch, 10);
    }
    assert!(writes.hits().iter().all(|h| h.does.writes) && reads.hits().iter().all(|h| h.does.reads));
    assert_eq!(quiet.count(), 0, "nobody uses its neighbour");

    // Under fire: a report that is on its way while the slots change must not end the game or count for another.
    for _ in 0..60 {
        watcher.remove(&any);
        watcher.add(&quiet).unwrap();
        watcher.remove(&writes);
        std::thread::sleep(Duration::from_millis(3));
        watcher.add(&any).unwrap();
        watcher.add(&writes).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        watcher.remove(&quiet);
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    }
    assert_eq!(quiet.count(), 0);
    let before = writes.count();
    wait_for(&writes, before + 5);
    watcher.remove(&writes);
    let stopped = writes.count();
    let more = any.count() + 10;
    wait_for(&any, more);
    assert_eq!(writes.count(), stopped, "a stopped one counts no more, the others go on");
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

/// Longer than the second after a change in which any report counts as ours.
#[test]
fn many_threads_at_one_place_do_not_end_the_game() {
    let mut game = start_as("crowd");
    let watcher = watcher(&game);
    let watch = Watch::new(game.1, 8, Access::Reads, 8);
    for round in 1..=3 {
        watcher.add(&watch).unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        wait_for(&watch, 400 * round);
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
        watcher.remove(&watch);
    }
    assert!(watch.hits().iter().all(|h| h.does.reads));
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn hidden_threads_do_not_end_the_game() {
    let mut game = start_as("hidden");
    let watcher = watcher(&game);
    let watch = Watch::new(game.1, 8, Access::Reads, 8);
    watcher.add(&watch).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    // The thread that does not hide.
    wait_for(&watch, 20);
    assert!(watcher.take_problem().unwrap().contains("hide from debuggers"));
    // A breakpoint in the code would be met by the others too.
    let code = Watch::new(watch.hits()[0].address, 0, Access::Code, 8);
    code.set_wish(Kind::Software);
    assert!(watcher.add(&code).unwrap_err().contains("hides threads"));
    watcher.pause();
    std::thread::sleep(Duration::from_millis(300));
    watcher.go();
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn a_hit_has_registers_and_stack() {
    let game = start();
    let process = Process::open(game.0.id()).unwrap();
    for hit in hits(&game, Access::Writes) {
        let moment = &hit.last;
        assert!(moment.registers.contains(&game.1), "some register leads to the place: {:X?}", moment.registers);
        assert!(moment.ip > hit.address && moment.ip - hit.address < 16);
        assert!(moment.stack.len() > 64 && moment.thread != 0);
        let meaning = explain(&process, hit.address, true, moment).unwrap();
        assert_eq!(meaning.words.as_deref(), Some("Wrote 5"));
        let calls = |v| scry_core::moment::call_before(&process, v, true).is_some();
        assert!(moment.slots(8).any(calls), "somebody called it");
    }
}

#[test]
fn tells_reading_from_writing_and_lets_go() {
    let mut game = start();
    let writes = hits(&game, Access::Writes);
    assert!(!writes.is_empty() && writes.iter().all(|h| h.does.writes && !h.does.reads), "{writes:?}");
    let reads = hits(&game, Access::Reads);
    assert!(!reads.is_empty() && reads.iter().all(|h| h.does.reads && !h.does.writes), "{reads:?}");
    let any = hits(&game, Access::Any);
    let has = |all: &[Hit]| all.iter().all(|h| any.iter().any(|a| a.address == h.address));
    assert!(has(&writes) && has(&reads), "{any:?} {writes:?} {reads:?}");
    // Letting go in the middle of it all. A report nobody answers, or a watch left over, would end the game.
    for _ in 0..30 {
        let watcher = watcher(&game);
        watcher.add(&Watch::new(game.1, 4, Access::Any, 8)).unwrap();
        std::thread::sleep(Duration::from_millis(15));
        drop(watcher);
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn an_instruction_shows_what_it_touches() {
    let mut game = start();
    let watcher = watcher(&game);
    let places: Vec<u64> = (16..19).map(|i| game.1 + 4 * i).collect();
    let writes = Watch::new(places[0], 4, Access::Writes, 8);
    watcher.add(&writes).unwrap();
    wait_for(&writes, 3);
    let code = Watch::new(writes.hits()[0].address, 0, Access::Code, 8);
    assert_eq!(code.slots(), 1);
    watcher.add(&code).unwrap();
    // Every run is counted once, although the instruction reports before it runs.
    let (before, hits_before) = (writes.count(), code.count());
    wait_for(&code, hits_before + 90);
    let runs = (writes.count() - before) as f64;
    let per_place = (code.count() - hits_before) as f64 / 3.0;
    assert!((runs - per_place).abs() <= 3.0, "{runs} {per_place}");
    let mut found: Vec<u64> = code.hits().iter().map(|h| h.address).collect();
    found.sort();
    assert_eq!(found, places);
    for hit in code.hits() {
        assert!(hit.does.writes && !hit.does.reads && hit.last.is_before && hit.last.ip == code.address);
    }
    let process = Process::open(game.0.id()).unwrap();
    let words = explain(&process, code.address, true, &code.hits()[0].last).unwrap().words;
    assert_eq!(words.as_deref(), Some("Wrote 9"));
    // Coming and going while it runs into it all the time.
    for _ in 0..60 {
        watcher.remove(&code);
        std::thread::sleep(Duration::from_millis(2));
        watcher.add(&code).unwrap();
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    }
    let before = code.count();
    wait_for(&code, before + 10);
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn a_game_that_ends_ends_the_watch() {
    let mut game = start();
    let (watcher, watch) = (watcher(&game), Watch::new(game.1, 4, Access::Any, 8));
    watcher.add(&watch).unwrap();
    game.0.kill().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while watcher.is_running() || watch.is_running() {
        assert!(Instant::now() < end, "still waits");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The PowerShell of 32 bits that is part of Windows, writing to its own memory.
#[test]
fn a_32_bit_game_is_watched_too() {
    a_32_bit_game(Method::Windows);
}

#[test]
fn a_32_bit_game_is_watched_by_the_veh_debugger_too() {
    a_32_bit_game(Method::Veh);
}

fn a_32_bit_game(method: Method) {
    let windows = std::env::var("WINDIR").unwrap();
    let script = "$m=[Runtime.InteropServices.Marshal];$p=$m::AllocHGlobal(16);\"place {0:X}\" -f $p.ToInt64();\
                  for($i=0;$i -lt 20000;$i++){$m::WriteInt32($p,5);$m::WriteInt64($p,8,7);[Threading.Thread]::Sleep(1)}";
    let mut command = Command::new(format!("{windows}\\SysWOW64\\WindowsPowerShell\\v1.0\\powershell.exe"));
    let mut child = command.args(["-NoProfile", "-Command", script]).stdout(Stdio::piped()).spawn().unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let place = lines.map_while(Result::ok).find_map(|l| l.strip_prefix("place ").map(String::from)).unwrap();
    let mut game = Game(child, u64::from_str_radix(&place, 16).unwrap());
    let process = Process::open(game.0.id()).unwrap();
    assert!(!process.is_64);
    let watcher = Watcher::start_with(Arc::new(Process::open(game.0.id()).unwrap()), method).unwrap();
    let small = Watch::new(game.1, 4, Access::Writes, 4);
    let long = Watch::new(game.1 + 8, 8, Access::Writes, 4);
    assert_eq!((small.slots(), long.slots()), (1, 2), "8 bytes are two places for 32 bits");
    watcher.add(&small).unwrap();
    watcher.add(&long).unwrap();
    wait_for(&small, 10);
    wait_for(&long, 10);
    let hit = &small.hits()[0];
    assert!(hit.last.registers[..8].contains(&game.1), "{:X?}", hit.last.registers);
    assert!(hit.last.ip > hit.address && !hit.last.stack.is_empty());
    let words = explain(&process, hit.address, false, &hit.last).unwrap().words;
    assert_eq!(words.as_deref(), Some("Wrote 5"));
    let code = Watch::new(hit.address, 0, Access::Code, 4);
    watcher.add(&code).unwrap();
    wait_for(&code, 10);
    assert!(code.hits().iter().any(|h| h.address == game.1), "{:X?}", code.hits()[0].address);
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

/// Not a test either: only a thread that hides from debuggers reads the place.
#[test]
#[ignore]
fn only_hidden() {
    static PLACE: AtomicU64 = AtomicU64::new(7);
    // This thread, ThreadHideFromDebugger
    assert_eq!(unsafe { NtSetInformationThread(-2, 17, std::ptr::null(), 0) }, 0);
    println!("\nplace {:X}", PLACE.as_ptr() as u64);
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        std::hint::black_box(PLACE.load(Relaxed));
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn veh_watcher(game: &Game) -> Watcher {
    let process = Arc::new(Process::open(game.0.id()).unwrap());
    Watcher::start_with(process, Method::Veh).unwrap()
}

#[test]
fn the_veh_debugger_sees_hidden_threads() {
    let mut game = start_as("only_hidden");
    let watcher = veh_watcher(&game);
    let watch = Watch::new(game.1, 8, Access::Reads, 8);
    watcher.add(&watch).unwrap();
    wait_for(&watch, 40);
    assert!(watch.hits().iter().all(|h| h.does.reads));
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn the_veh_debugger_watches_comes_back_and_lets_go() {
    let mut game = start();
    let process = Process::open(game.0.id()).unwrap();
    // Each round finds the handler of the one before.
    let mut blocks = Vec::new();
    for _ in 0..3 {
        let watcher = veh_watcher(&game);
        let new = |offset: u64, access| Watch::new(game.1 + offset, 4, access, 8);
        let (writes, quiet) = (new(0, Access::Writes), new(4, Access::Any));
        watcher.add(&writes).unwrap();
        watcher.add(&quiet).unwrap();
        wait_for(&writes, 40);
        assert_eq!(quiet.count(), 0);
        let hit = writes.hits()[0].clone();
        assert!(hit.does.writes && hit.last.registers.contains(&game.1) && hit.last.stack.len() > 64);
        assert_eq!(explain(&process, hit.address, true, &hit.last).unwrap().words.as_deref(), Some("Wrote 5"));
        let code = Watch::new(hit.address, 0, Access::Code, 8);
        watcher.add(&code).unwrap();
        wait_for(&code, 20);
        assert!(code.hits().iter().any(|h| h.address == game.1));
        drop(watcher);
        blocks.push(process.regions().iter().filter(|r| r.executable).count());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    }
    assert!(blocks.windows(2).all(|w| w[1] <= w[0]), "one handler: {blocks:?}");
}

#[test]
fn a_crowd_waits_for_the_veh_debugger() {
    let mut game = start_as("crowd");
    let watcher = veh_watcher(&game);
    let watch = Watch::new(game.1, 8, Access::Reads, 8);
    for round in 1..=3 {
        watcher.add(&watch).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        wait_for(&watch, 400 * round);
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
        watcher.remove(&watch);
    }
    watcher.add(&watch).unwrap();
    drop(watcher);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn the_veh_debugger_stops_at_a_breakpoint_that_a_hidden_thread_meets() {
    let mut game = start_as("only_hidden");
    let watcher = veh_watcher(&game);
    let watch = Watch::new(game.1, 8, Access::Reads, 8);
    watcher.add(&watch).unwrap();
    wait_for(&watch, 5);
    let at = watch.hits()[0].address;
    watcher.remove(&watch);
    for kind in [Kind::Hardware, Kind::Software] {
        let point = Watch::stop_at(at, 1, Access::Code, 8);
        point.set_wish(kind);
        watcher.add(&point).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !matches!(watcher.flow(), Flow::Stopped(_)) {
            assert!(Instant::now() < end, "never stopped as {kind:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
        watcher.remove(&point);
        watcher.go();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
    }
}
