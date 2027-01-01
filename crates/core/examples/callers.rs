//! Something harmless with a function that is called in every way there is. First it prints where its functions are.
//! For each line it reads, such as `50`, it goes that many rounds, and for `fast` it only calls, for a while.
//! With `play` as its argument it goes on by itself. It has no libraries, so `rustc` alone makes it, also for 32 bit.

use std::arch::naked_asm;
use std::hint::black_box;
use std::io::BufRead;
use std::time::{Duration, Instant};

static mut HEALTH: u32 = 0;

/// The one to watch. In every round it is called 6 times.
#[inline(never)]
extern "C" fn add_health(amount: u32) -> u32 {
    unsafe {
        HEALTH = HEALTH.wrapping_add(black_box(amount));
        HEALTH
    }
}

/// Only goes on there, which then returns for it.
#[unsafe(naked)]
extern "C" fn jump_on(amount: u32) -> u32 {
    naked_asm!("jmp {}", sym add_health)
}

#[inline(never)]
extern "C" fn eat() {
    black_box(add_health(1));
    black_box(add_health(2));
}

#[inline(never)]
extern "C" fn by_pointer() {
    let pointer: extern "C" fn(u32) -> u32 = black_box(add_health);
    black_box(pointer(3));
}

#[inline(never)]
extern "C" fn by_jump() {
    black_box(jump_on(4));
}

/// Called from two places itself.
#[inline(never)]
extern "C" fn drink(amount: u32) {
    let taken = black_box([amount; 5]);
    black_box(add_health(taken[2]));
}

#[inline(never)]
extern "C" fn at_the_well() {
    drink(5);
    black_box(());
}

#[inline(never)]
extern "C" fn in_the_tavern() {
    let table = black_box([7u32; 9]);
    drink(table[4]);
    black_box(&table);
}

#[inline(never)]
fn round() {
    eat();
    by_pointer();
    by_jump();
    at_the_well();
    in_the_tavern();
}

fn main() {
    let functions: [usize; 7] = [
        add_health as *const () as usize,
        jump_on as *const () as usize,
        eat as *const () as usize,
        by_pointer as *const () as usize,
        by_jump as *const () as usize,
        drink as *const () as usize,
        at_the_well as *const () as usize,
    ];
    let more = in_the_tavern as *const () as usize;
    println!("{} {more:X}", functions.map(|f| format!("{f:X}")).join(" "));
    if std::env::args().any(|a| a == "play") {
        for _ in 0..6000 {
            round();
            std::thread::sleep(Duration::from_millis(100));
        }
        return;
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut count = 0u64;
        if line == "fast" {
            let end = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < end {
                (0..100).for_each(|n| _ = black_box(add_health(n)));
                count += 100;
            }
        } else {
            (0..line.parse().unwrap()).for_each(|_| round());
        }
        println!("{count}");
    }
}
