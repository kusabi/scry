//! Something harmless to step through: it counts, and then waits inside Windows for a moment, for two minutes. First
//! it prints where its numbers are and where a turn begins. It has no libraries, so `rustc` alone makes it, also for
//! 32 bit.

use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Sleep(milliseconds: u32);
}

#[repr(align(16))]
struct Numbers([AtomicU32; 24]);

static NUMBERS: Numbers = Numbers([const { AtomicU32::new(0) }; 24]);

#[inline(never)]
extern "C" fn turn() {
    NUMBERS.0[0].fetch_add(1, SeqCst);
    // Not the sleep of Rust, which waits for a timer instead.
    unsafe { Sleep(1) };
}

fn main() {
    println!("place {:X} {:X}", &raw const NUMBERS as usize, turn as *const () as usize);
    let end = Instant::now() + Duration::from_secs(120);
    while Instant::now() < end {
        turn();
    }
}
