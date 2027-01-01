//! Something harmless to trace, with what makes that hard: locks, exceptions, Windows calling back, flags on the
//! stack. First it prints where its functions and its three counters are; then it goes on until it is ended, or for
//! two minutes. It has no libraries, so `rustc` alone makes it, also for 32 bit.

use std::arch::naked_asm;
use std::hint::black_box;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut Report) -> i32) -> usize;
    fn EnumSystemCodePagesA(found: extern "system" fn(*const u8) -> i32, flags: u32) -> i32;
}

#[repr(C)]
struct Report {
    code: *const u32,
    registers: *mut u8,
}

static ROUNDS: AtomicU32 = AtomicU32::new(0);
static WORK: AtomicU32 = AtomicU32::new(0);
static SLOW: AtomicU32 = AtomicU32::new(0);
static LOCK: Mutex<u32> = Mutex::new(0);

/// Goes on after an `ud2`, as a game does that handles its own mistakes.
unsafe extern "system" fn handle(report: *mut Report) -> i32 {
    unsafe {
        if *(*report).code != 0xC000_001D {
            return 0;
        }
        let ip = (*report).registers.add(if cfg!(target_pointer_width = "64") { 0xf8 } else { 0xb8 });
        let ip = &mut *ip.cast::<usize>();
        *ip += 2;
        if *(*ip as *const [u8; 2]) == [0x90, 0x90] {
            std::thread::sleep(Duration::from_millis(40));
        }
        -1
    }
}

#[unsafe(naked)]
extern "C" fn fails() {
    naked_asm!("nop", "ud2", "nop", "ret")
}

/// The two `nop` tell the handler to take its time.
#[unsafe(naked)]
extern "C" fn fails_slowly() {
    naked_asm!("nop", "ud2", "nop", "nop", "ret")
}

/// Flags that go to the stack and come back: a mark of the debugger must not be among them.
#[cfg(target_pointer_width = "64")]
#[unsafe(naked)]
extern "C" fn flags() -> usize {
    naked_asm!("pushfq", "pop rax", "push rax", "popfq", "nop", "ret")
}

#[cfg(target_pointer_width = "32")]
#[unsafe(naked)]
extern "C" fn flags() -> usize {
    naked_asm!("pushfd", "pop eax", "push eax", "popfd", "nop", "ret")
}

#[inline(never)]
extern "C" fn copies(from: &[u8; 200], to: &mut [u8; 200]) {
    #[cfg(target_pointer_width = "64")]
    unsafe {
        std::arch::asm!("rep movsb", inout("rcx") 200usize => _, inout("rdi") to => _, inout("rsi") from => _)
    }
    #[cfg(target_pointer_width = "32")]
    unsafe {
        std::arch::asm!("push esi", "mov esi, {from}", "rep movsb", "pop esi",
            from = in(reg) from, inout("ecx") 200usize => _, inout("edi") to => _)
    }
}

extern "system" fn called_back(_: *const u8) -> i32 {
    black_box(0)
}

#[inline(never)]
extern "C" fn calls_back() -> u32 {
    unsafe { EnumSystemCodePagesA(called_back, 1) };
    black_box(7)
}

/// Both threads want the same lock.
#[inline(never)]
extern "C" fn locks() {
    let mut inside = LOCK.lock().unwrap();
    *inside = black_box(inside.wrapping_add(1));
}

#[inline(never)]
extern "C" fn work(n: u32) -> u32 {
    let mut out = n;
    for i in 0..10 {
        out = black_box(out.wrapping_mul(31).wrapping_add(i));
    }
    WORK.fetch_add(1, SeqCst);
    out
}

#[inline(never)]
extern "C" fn round() {
    // The mark would be bit 8.
    assert_eq!(flags() & 0x100, 0);
    let (from, mut to) = ([7; 200], [0; 200]);
    copies(&from, &mut to);
    assert_eq!(from, black_box(to));
    locks();
    std::thread::sleep(Duration::from_millis(1));
    calls_back();
    fails();
    ROUNDS.fetch_add(1, SeqCst);
}

extern "C" fn short() {
    black_box(work(1));
}

fn main() {
    unsafe { AddVectoredExceptionHandler(1, handle) };
    let functions = [round, short, locks, fails].map(|f: extern "C" fn()| f as usize);
    let others = [work as *const () as usize, called_back as *const () as usize, calls_back as *const () as usize];
    let all = functions.into_iter().chain(others).chain([&raw const ROUNDS as usize, &raw const WORK as usize]);
    let all = all.chain([fails_slowly as *const () as usize, &raw const SLOW as usize]);
    println!("{}", all.map(|at| format!("{at:X}")).collect::<Vec<_>>().join(" "));
    let end = Instant::now() + Duration::from_secs(120);
    std::thread::spawn(move || {
        while Instant::now() < end {
            for n in 0..50 {
                black_box(work(n));
            }
            locks();
        }
    });
    std::thread::spawn(move || {
        while Instant::now() < end {
            fails_slowly();
            SLOW.fetch_add(1, SeqCst);
        }
    });
    while Instant::now() < end {
        round();
        std::thread::spawn(short).join().unwrap();
    }
}
