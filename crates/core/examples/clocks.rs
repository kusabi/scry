//! Something harmless whose clocks can be made to run faster or slower: asks for the time all the time, in several
//! threads. For each line it reads it prints the real time and what each clock says, and then what was wrong so far.
//! It has no libraries, so `rustc` alone makes it, also for 32 bit.

use std::ffi::{CStr, c_char, c_void};
use std::io::BufRead;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(out: *mut u64) -> i32;
    fn QueryPerformanceFrequency(out: *mut u64) -> i32;
    fn GetTickCount() -> u32;
    fn GetTickCount64() -> u64;
    fn GetSystemTimePreciseAsFileTime(out: *mut [u32; 2]);
    fn GetSystemTimeAsFileTime(out: *mut [u32; 2]);
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeGetTime() -> u32;
    fn timeBeginPeriod(period: u32) -> u32;
}

type Counter = unsafe extern "system" fn(*mut u64) -> i32;
type Ticks = unsafe extern "system" fn() -> u32;
type Ticks64 = unsafe extern "system" fn() -> u64;

/// The fastest that the tests make it run.
const FASTEST: u64 = 5;
const NAMES: [&str; 8] = [
    "QueryPerformanceCounter",
    "GetTickCount64",
    "GetTickCount",
    "timeGetTime",
    "ntdll.RtlQueryPerformanceCounter",
    "kernelbase.QueryPerformanceCounter",
    "kernelbase.GetTickCount64",
    "kernelbase.GetTickCount",
];

fn find(module: &CStr, name: &CStr) -> usize {
    let at = unsafe { GetProcAddress(LoadLibraryA(module.as_ptr()), name.as_ptr()) };
    assert!(!at.is_null(), "{name:?} is missing");
    at as usize
}

/// In units of 100 ns. No function is asked: Windows keeps it in the memory of every process.
fn real_time() -> u64 {
    loop {
        let part = |at: usize| unsafe { std::ptr::read_volatile(at as *const u32) };
        let (high, low, again) = (part(0x7ffe000c), part(0x7ffe0008), part(0x7ffe0010));
        if high == again {
            return (high as u64) << 32 | low as u64;
        }
    }
}

/// What each clock says, in units of 100 ns.
fn clock(number: usize) -> u64 {
    static FOUND: OnceLock<[usize; 4]> = OnceLock::new();
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    let found = FOUND.get_or_init(|| {
        [
            find(c"ntdll.dll", c"RtlQueryPerformanceCounter"),
            find(c"kernelbase.dll", c"QueryPerformanceCounter"),
            find(c"kernelbase.dll", c"GetTickCount64"),
            find(c"kernelbase.dll", c"GetTickCount"),
        ]
    });
    let counter = |ask: Counter| unsafe {
        let mut out = 0;
        assert_ne!(ask(&mut out), 0);
        let frequency = FREQUENCY.get_or_init(|| {
            let mut out = 0;
            QueryPerformanceFrequency(&mut out);
            out
        });
        (out as u128 * 10_000_000 / *frequency as u128) as u64
    };
    unsafe {
        match number {
            0 => counter(QueryPerformanceCounter),
            1 => GetTickCount64() * 10_000,
            2 => GetTickCount() as u64 * 10_000,
            3 => timeGetTime() as u64 * 10_000,
            4 | 5 => counter(std::mem::transmute::<usize, Counter>(found[number - 4])),
            6 => std::mem::transmute::<usize, Ticks64>(found[2])() * 10_000,
            _ => std::mem::transmute::<usize, Ticks>(found[3])() as u64 * 10_000,
        }
    }
}

/// How far the exact time of day is from the plain one, in units of 100 ns.
fn time_of_day_is_off() -> u64 {
    let (mut exact, mut plain) = ([0; 2], [0; 2]);
    unsafe {
        GetSystemTimeAsFileTime(&mut plain);
        GetSystemTimePreciseAsFileTime(&mut exact);
    }
    let whole = |t: [u32; 2]| (t[1] as u64) << 32 | t[0] as u64;
    whole(exact).abs_diff(whole(plain))
}

static WRONG: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The latest time that any thread was given.
static LATEST: [AtomicU64; NAMES.len()] = [const { AtomicU64::new(0) }; NAMES.len()];
static IS_OVER: AtomicBool = AtomicBool::new(false);

fn keep_asking() {
    let mut before = [None; NAMES.len()];
    while !IS_OVER.load(Relaxed) {
        for (number, before) in before.iter_mut().enumerate() {
            let latest = LATEST[number].load(SeqCst);
            let began = real_time();
            let now = clock(number);
            let ended = real_time();
            LATEST[number].fetch_max(now, SeqCst);
            // Not later than what any thread had seen before we asked.
            if now < latest && WRONG[0].fetch_add(1, SeqCst) < 5 {
                eprintln!("{} went back by {} from {latest}", NAMES[number], latest - now);
            }
            if let Some((was, then)) = *before
                && now > was
                && now - was > (ended - then + 400_000) * FASTEST
                && WRONG[1].fetch_add(1, SeqCst) < 5
            {
                eprintln!("{} jumped by {} within {}", NAMES[number], now - was, ended - then);
            }
            *before = Some((now, began));
        }
    }
}

fn main() {
    unsafe { timeBeginPeriod(1) };
    let threads: Vec<_> = (0..3).map(|_| std::thread::spawn(keep_asking)).collect();
    println!("ready");
    for _ in std::io::stdin().lock().lines() {
        let clocks: Vec<String> = (0..NAMES.len()).map(|n| clock(n).to_string()).collect();
        let (back, jumps) = (WRONG[0].load(SeqCst), WRONG[1].load(SeqCst));
        println!("{} {} {} {back} {jumps}", real_time(), clocks.join(" "), time_of_day_is_off());
    }
    IS_OVER.store(true, Relaxed);
    threads.into_iter().for_each(|t| t.join().unwrap());
}
