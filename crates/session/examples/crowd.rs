//! Measures the pointer scan on a program with a lot of memory full of pointers, which it starts itself.
//! `crowd [gigabytes] [pointers on the way] [largest offset]`, with `engine` optimised as in the app:
//! `cargo run --config profile.dev.package.scry-core.opt-level=3 -p scry-session --example crowd`

use scry_core::pointers::Settings;
use scry_core::value::{Number, Style, ValueType};
use scry_session::{Action, Aim, Session, SortBy, Way, Wish};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Fixed places, as a game has them. The first two lead to the target, by 3 and by 5 pointers.
static ROOTS: [AtomicU64; 4000] = [const { AtomicU64::new(0) }; 4000];

/// Of 8 bytes.
const OBJECT: usize = 32;

fn random(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 8) as usize
}

/// Objects in a row, each with 8 pointers: half of them to others nearby.
fn game(gigabytes: usize) {
    let mut words = vec![0u64; gigabytes << 27];
    let base = words.as_ptr() as u64;
    let count = words.len() / OBJECT;
    let place = |object: usize| base + (object * OBJECT * 8) as u64;
    const PART: usize = OBJECT << 16;
    let parts: Vec<_> = words.chunks_mut(PART).enumerate().collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut shares: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    parts.into_iter().for_each(|part| shares[part.0 % threads].push(part));
    std::thread::scope(|scope| {
        for share in shares {
            scope.spawn(move || {
                for (n, part) in share {
                    let mut seed = n as u64 + 0x9E37_79B9;
                    for i in (0..part.len()).step_by(4) {
                        let object = (n * PART + i) / OBJECT;
                        let near = (object + random(&mut seed) % 2000).saturating_sub(1000).min(count - 1);
                        let far = random(&mut seed) % count;
                        part[i] = place(if i % 8 == 0 { near } else { far });
                        part[i + 1] = (random(&mut seed) % 1000) as u64;
                    }
                }
            });
        }
    });
    let mut seed = 7;
    ROOTS.iter().for_each(|root| root.store(place(random(&mut seed) % count), Relaxed));
    let object = |i: usize| count / 10 * i + 5;
    let target = place(object(1)) + 0x48;
    // From the target back: where the pointer is in its object, and what it leads to.
    let mut link =
        |from: usize, offset: usize, to: usize| words[object(from) * OBJECT + offset / 8] = place(object(to));
    link(2, 0x28, 1);
    link(3, 0x18, 2);
    link(4, 0x70, 3);
    link(5, 0xE8, 4);
    ROOTS[0].store(place(object(3)), Relaxed);
    ROOTS[1].store(place(object(5)), Relaxed);
    println!("{target:X} {:X}", ROOTS.as_ptr() as u64);
    std::thread::sleep(std::time::Duration::from_secs(300));
    std::hint::black_box(&words);
}

/// The most memory this program has used, in megabytes.
fn peak() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, out: *mut usize, size: u32) -> i32;
    }
    // Its size and the number of page faults, then the most memory.
    let mut out = [0; 9];
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), out.as_mut_ptr(), size_of_val(&out) as u32) };
    out[1] >> 20
}

struct Game(Child);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "game") {
        game(args[1].parse().unwrap());
        return Ok(());
    }
    let gigabytes = args.first().map_or("4", String::as_str);
    let mut settings = Settings::default();
    if let Some(depth) = args.get(1) {
        settings.depth = depth.parse().unwrap();
    }
    if let Some(reach) = args.get(2) {
        settings.reach = u64::from_str_radix(reach, 16).unwrap();
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    let mut game = Game(command.args(["game", gigabytes]).stdout(Stdio::piped()).spawn().unwrap());
    let line = BufReader::new(game.0.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    let places: Vec<u64> = line.split(' ').map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
    let mut s = Session::default();
    s.apply(Action::Attach(game.0.id()))?;
    let start = places[1] - s.modules[0].base;
    let way = |start: u64, offsets: &[u64]| Way { module: s.modules[0].name.clone(), start, offsets: offsets.into() };
    let real = [way(start, &[0x18, 0x28, 0x48]), way(start + 8, &[0xE8, 0x70, 0x18, 0x28, 0x48])];

    println!("{gigabytes} GB, {} pointers, offsets up to {:X}; {} MB before", settings.depth, settings.reach, peak());
    let wait = |s: &mut Session, what: &str, since: Instant| {
        while s.pointers.progress().is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            s.poll();
        }
        println!("{what}: {:.2} s, at most {} MB", since.elapsed().as_secs_f32(), peak());
        s.messages.drain(..).for_each(|m| println!("{}", m.text));
        let kept = s.pointers.kept.clone().unwrap_or_default();
        let has = real.each_ref().map(|way| kept.all.contains(way));
        let mut lengths = [0; 11];
        kept.all.iter().for_each(|way| lengths[way.offsets.len()] += 1);
        println!("{} ways, by length {:?}; has the real ones: {has:?}", kept.all.len(), &lengths[1..]);
    };
    let since = Instant::now();
    s.apply(Action::FindPointers { name: "Target".into(), target: places[0], settings })?;
    wait(&mut s, "Search", since);
    let since = Instant::now();
    s.apply(Action::ComparePointers(Aim::Address(places[0])))?;
    println!("Compare held the session for {:.1} ms", since.elapsed().as_secs_f32() * 1000.0);
    wait(&mut s, "Compare", since);
    let kind = Some((ValueType::number(Number::Int), Style::default()));
    let by = |by| Wish { order: Some((by, true)), kind, ..Default::default() };
    for (what, wish) in [
        ("Sort by start", by(SortBy::Start)),
        ("Sort by offset", by(SortBy::Offset(0))),
        ("Sort by address", by(SortBy::Address)),
        ("Sort by value", by(SortBy::Value)),
        ("Filter by offset", Wish { offsets: vec![0x18], ..Default::default() }),
        ("Filter by value", Wish { value: Some("5".into()), kind, ..Default::default() }),
    ] {
        let since = Instant::now();
        s.apply(Action::ListPointers(wish))?;
        let held = since.elapsed().as_secs_f32() * 1000.0;
        while s.pointers.list.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            s.poll();
        }
        let took = since.elapsed().as_secs_f32() * 1000.0;
        let left = s.pointers.list.latest.as_ref().map_or(0, |list| list.rows.len());
        println!("{what}: {took:.0} ms, held the session for {held:.1} ms, {left} on show");
    }
    let file = std::env::temp_dir().join(format!("scry-crowd-{}.pointers", std::process::id()));
    for (what, action) in [("Save", Action::SavePointers(file.clone())), ("Open", Action::OpenPointers(file.clone()))] {
        let since = Instant::now();
        s.apply(action)?;
        println!("{what} held the session for {:.0} ms", since.elapsed().as_secs_f32() * 1000.0);
    }
    let _ = std::fs::remove_file(file);
    Ok(())
}
