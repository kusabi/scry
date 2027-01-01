//! A known target to practise and test on. It shows where its values are.
//!
//! It reads commands, one a line. An empty one, so Enter, changes gold and health.
//! It ends with its input, so that nothing is left behind when a test ends.

mod hidden;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_GUARD, PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualAlloc,
    VirtualProtect,
};
use windows::Win32::System::SystemServices::DLL_THREAD_ATTACH;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, Sleep, SuspendThread, WaitForSingleObject};

/// Changed by Enter.
static GOLD: AtomicU32 = AtomicU32::new(31337);
static HEALTH: AtomicU32 = AtomicU32::new(0);
/// Written by two threads as fast as they can, each with an instruction of its own.
static BUSY: AtomicU32 = AtomicU32::new(0);
/// Bits 1 and 4 to 9 are only changed by the command `flip_flags`. The others never stop changing:
/// 2 and 3 flip, 10 to 15 flip, and 16 to 31 count. Each change is one atomic instruction, so
/// that the bits that are not changed are never touched.
static FLAGS: AtomicU32 = AtomicU32::new(0);
/// Written every 2 ms, by one instruction.
static CALM: AtomicU32 = AtomicU32::new(0);
/// Read every 2 ms.
static ONLY_READ: AtomicU32 = AtomicU32::new(0);
/// Written once by each of many threads, one after another.
static BY_NEW_THREADS: AtomicU32 = AtomicU32::new(0);
/// Written by the threads of the command `slow`.
static BY_SLOW_THREADS: AtomicU32 = AtomicU32::new(0);

/// A node of the chain below: four words.
type Node = [AtomicU64; 4];

/// The start of a chain of pointers, `[[chain_root]+10]+8`: this word holds where the first node
/// is, the word of the first node at 10 holds where the second is, and that at 8 is the value.
static CHAIN_ROOT: AtomicUsize = AtomicUsize::new(0);
/// The nodes that the chain leads to now. Older ones stay where they were, with what they held.
static CHAIN_NODES: Mutex<Option<(&'static Node, &'static Node)>> = Mutex::new(None);
/// What the value of the chain is at first.
const CHAIN_VALUE: u64 = 4242;

/// New nodes in other places, with the value of the old ones, and the chain now leads to them.
fn move_chain() {
    let (first, second): (&'static Node, &'static Node) = (Box::leak(Box::default()), Box::leak(Box::default()));
    let mut nodes = CHAIN_NODES.lock().unwrap_or_else(|e| e.into_inner());
    let value = nodes.map_or(CHAIN_VALUE, |(_, old)| old[1].load(Relaxed));
    second[1].store(value, Relaxed);
    first[2].store(second.as_ptr() as u64, Relaxed);
    CHAIN_ROOT.store(first.as_ptr() as usize, Relaxed);
    *nodes = Some((first, second));
}

/// Counted by `tick`.
static TICKS: AtomicU32 = AtomicU32::new(0);

/// A line of code to stop at: a thread runs it every 2 ms, from its first instruction.
#[inline(never)]
extern "C" fn tick() {
    TICKS.fetch_add(1, Relaxed);
}

/// Counted by `inner` and `outer`.
static INNERS: AtomicU32 = AtomicU32::new(0);

/// Called by `outer`: a function to step into, and out of.
#[inline(never)]
extern "C" fn inner() {
    INNERS.fetch_add(1, Relaxed);
}

/// Where `outer` calls through: a call that is not made at the place, whatever the build.
static CALLEE: extern "C" fn() = inner;

/// Calls `inner`, and does a little after: lines to step through. A thread runs it every 2 ms.
#[inline(never)]
extern "C" fn outer() {
    CALLEE();
    INNERS.fetch_add(1000, Relaxed);
}

/// Set (by a write to memory) to let the thread of the command `wait` go on to its wait.
static GO: AtomicU32 = AtomicU32::new(0);
/// Waits that ended.
static WAITED: AtomicU32 = AtomicU32::new(0);
/// What the wait is for, set by the command `release`.
static EVENT: AtomicUsize = AtomicUsize::new(0);

/// Waits for the command `release`: a step into it ends in a wait that does not end.
#[inline(never)]
extern "C" fn wait_for_release() {
    let event = HANDLE(EVENT.load(Relaxed) as *mut c_void);
    // SAFETY: the event is ours, and lives as long as the program.
    unsafe { WaitForSingleObject(event, INFINITE) };
    WAITED.fetch_add(1, Relaxed);
}

fn outer_it() {
    outer();
}

/// Named by the code of `callee` and by nothing else.
static USED: AtomicU32 = AtomicU32::new(0);

/// Called straight from `caller`, which is the only one to call it.
#[inline(never)]
extern "C" fn callee() {
    USED.fetch_add(1, Relaxed);
}

#[inline(never)]
extern "C" fn caller() {
    callee();
}

/// A text as UTF-16, with the zero at the end.
const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let bytes = text.as_bytes();
    let mut units = [0; N];
    let mut i = 0;
    while i < bytes.len() {
        units[i] = bytes[i] as u16;
        i += 1;
    }
    units
}

static MANA: [u16; 12] = wide("Out of mana");

/// 0x00C0FFEE (12648430) as a console keeps it: the most significant byte first.
static BIG_ENDIAN: AtomicU32 = AtomicU32::new(12_648_430u32.swap_bytes());
/// Where the UTF-16 text "HeroOfTime" is, in memory that can be written, with a zero after.
static WIDE_NAME: AtomicUsize = AtomicUsize::new(0);

/// Code that refers to a text of each kind, and does nothing with them.
#[inline(never)]
extern "C" fn texts() {
    std::hint::black_box(c"Not enough gold".as_ptr());
    std::hint::black_box(MANA.as_ptr());
}

/// Whether threads take long to start from now on.
static SLOW: AtomicBool = AtomicBool::new(false);

/// Windows calls this in each thread, before its own code runs.
unsafe extern "system" fn on_thread(_: *mut c_void, reason: u32, _: *mut c_void) {
    if reason == DLL_THREAD_ATTACH && SLOW.swap(false, Relaxed) {
        // SAFETY: only waits. Rust's own sleep needs a thread that has started.
        unsafe { Sleep(scry_testbed::SLOWNESS.as_millis() as u32) };
    }
}

// SAFETY: a list of such functions is what this section is for.
#[used]
#[unsafe(link_section = ".CRT$XLB")]
static ON_THREAD: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = on_thread;

fn tick_it() {
    // Through a pointer, so that the call stays one.
    (std::hint::black_box(tick as extern "C" fn()))();
}

/// Runs `what` for ever on a thread of its own, with a pause in between.
fn every(pause: u64, what: fn()) -> std::thread::JoinHandle<()> {
    let running = Arc::new(Barrier::new(2));
    let runs = running.clone();
    let thread = std::thread::spawn(move || {
        runs.wait();
        loop {
            what();
            if pause > 0 {
                std::thread::sleep(Duration::from_millis(pause));
            }
        }
    });
    // So that it holds no lock of a thread that starts, when it is suspended later.
    running.wait();
    thread
}

/// A page that must not be touched: Windows notes the first touch, and lets it go after.
fn guard() -> *mut c_void {
    let kind = MEM_COMMIT | MEM_RESERVE;
    // SAFETY: new memory, anywhere.
    unsafe { VirtualAlloc(None, 4096, kind, PAGE_READWRITE | PAGE_GUARD) }
}

/// Bytes to find by a pattern, in memory that is like code: not writable. They lie across
/// the 4 MB at which a scan cuts a region into chunks.
fn pattern() -> *const u8 {
    const BYTES: [u8; 8] = [0x5C, 0x12, 0x9E, 0x77, 0xD3, 0x08, 0xAB, 0x41];
    let (size, at) = (8 << 20, (4 << 20) - 3);
    let kind = MEM_COMMIT | MEM_RESERVE;
    let mut old = PAGE_PROTECTION_FLAGS(0);
    // SAFETY: new memory of our own, large enough for the bytes at `at`.
    unsafe {
        let memory = VirtualAlloc(None, size, kind, PAGE_READWRITE).cast::<u8>();
        if memory.is_null() {
            return memory;
        }
        std::ptr::copy_nonoverlapping(BYTES.as_ptr(), memory.add(at), BYTES.len());
        VirtualProtect(memory.cast(), size, PAGE_EXECUTE_READ, &mut old).ok();
        memory.add(at)
    }
}

/// Eight values that `hurt` lowers, as a game lowers the health of each character.
static CELLS: [AtomicU32; 8] = [const { AtomicU32::new(100) }; 8];

/// Lowers each of eight values with one instruction: the first one, which works on a different
/// place each time round, and is the first of the function. A thread runs it every 2 ms.
/// `rcx` is the first value, `rdx` how many.
#[unsafe(naked)]
extern "C" fn hurt(_cells: *const AtomicU32, _count: usize) {
    std::arch::naked_asm!("2:", "sub dword ptr [rcx+rdx*4-4], 1", "dec rdx", "jnz 2b", "ret")
}

fn hurt_it() {
    hurt(CELLS.as_ptr(), CELLS.len());
}

/// A loop in one instruction, after some that do nothing: a thread in it never leaves.
#[unsafe(naked)]
extern "C" fn spin() {
    std::arch::naked_asm!("nop", "nop", "nop", "nop", "nop", "nop", "nop", "nop", "2:", "jmp 2b")
}

/// One line for each value: its name, value and address.
fn show(guard: *mut c_void, pattern: *const u8) {
    let health = f32::from_bits(HEALTH.load(Relaxed));
    println!("health {health} {:X}", HEALTH.as_ptr() as usize);
    for (name, value) in [
        ("flags", &FLAGS),
        ("busy", &BUSY),
        ("calm", &CALM),
        ("only_read", &ONLY_READ),
        ("by_new_threads", &BY_NEW_THREADS),
        ("by_slow_threads", &BY_SLOW_THREADS),
        ("by_hidden_thread", &hidden::BY_HIDDEN_THREAD),
    ] {
        println!("{name} {} {:X}", value.load(Relaxed), value.as_ptr() as usize);
    }
    println!("big_endian 12648430 {:X}", BIG_ENDIAN.as_ptr() as usize);
    println!("wide_name HeroOfTime {:X}", WIDE_NAME.load(Relaxed));
    println!("chain_root 0 {:X}", CHAIN_ROOT.as_ptr() as usize);
    // Where the value of the chain is, and what it holds: as the nodes of now have them.
    if let Some((_, second)) = *CHAIN_NODES.lock().unwrap_or_else(|e| e.into_inner()) {
        let value = &second[1];
        println!("chain {} {:X}", value.load(Relaxed), value.as_ptr() as usize);
    }
    // The count of calls, and the code that is called.
    println!("tick {} {:X}", TICKS.load(Relaxed), tick as *const () as usize);
    println!("outer 0 {:X}", outer as *const () as usize);
    // The code that lowers each of the eight values, and the first of them.
    println!("hurt 0 {:X}", hurt as *const () as usize);
    println!("cells {} {:X}", CELLS[0].load(Relaxed), CELLS.as_ptr() as usize);
    println!("inner {} {:X}", INNERS.load(Relaxed), inner as *const () as usize);
    println!("go 0 {:X}", GO.as_ptr() as usize);
    println!("waited {} {:X}", WAITED.load(Relaxed), WAITED.as_ptr() as usize);
    println!("wait_for_release 0 {:X}", wait_for_release as *const () as usize);
    println!("guard 0 {:X}", guard as usize);
    println!("pattern 0 {:X}", pattern as usize);
    // Its eight nops, and the jump back onto itself.
    println!("spin 0 {:X}", spin as *const () as usize);
    // For finding code: what `caller` calls, what only that names, and who uses the texts.
    caller();
    texts();
    println!("used 0 {:X}", USED.as_ptr() as usize);
    println!("callee 0 {:X}", callee as *const () as usize);
    println!("caller 0 {:X}", caller as *const () as usize);
    println!("texts 0 {:X}", texts as *const () as usize);
    // This function, whose name is in the PDB.
    println!("show 0 {:X}", show as *const () as usize);
    // Last, so that whoever reads this knows that it is complete.
    println!("gold {} {:X}", GOLD.load(Relaxed), GOLD.as_ptr() as usize);
}

fn main() {
    HEALTH.store(100f32.to_bits(), Relaxed);
    // SAFETY: a new event, that nothing else knows.
    let event = unsafe { CreateEventW(None, false, false, None) };
    EVENT.store(event.map_or(0, |e| e.0 as usize), Relaxed);
    every(0, || BUSY.store(BUSY.load(Relaxed).wrapping_add(1), Relaxed));
    let busy = every(0, || {
        BUSY.fetch_add(3, Relaxed);
    });
    every(2, || CALM.store(CALM.load(Relaxed) + 1, Relaxed));
    every(1, || {
        FLAGS.fetch_xor(0b1111_1100_0000_1100, Relaxed);
        FLAGS.fetch_add(1 << 16, Relaxed);
    });
    every(2, || {
        std::hint::black_box(ONLY_READ.load(Relaxed));
    });
    every(2, tick_it);
    every(2, outer_it);
    every(2, hurt_it);
    every(5, || {
        let write = || BY_NEW_THREADS.store(BY_NEW_THREADS.load(Relaxed) + 1, Relaxed);
        std::thread::spawn(write).join().ok();
    });
    let guard = guard();
    let pattern = pattern();
    move_chain();
    let name: &'static [u16; 11] = Box::leak(Box::new(wide("HeroOfTime")));
    WIDE_NAME.store(name.as_ptr() as usize, Relaxed);
    show(guard, pattern);

    for line in std::io::stdin().lines() {
        match line.as_deref() {
            Ok("") => {
                GOLD.store(GOLD.load(Relaxed) + 5, Relaxed);
                let health = f32::from_bits(HEALTH.load(Relaxed)) - 1.5;
                HEALTH.store(health.to_bits(), Relaxed);
            }
            Ok("show") => {}
            // Its own bits of `FLAGS` become what a test does not set them to.
            Ok("flip_flags") => {
                FLAGS.fetch_xor(0b11_1111_0010, Relaxed);
            }
            // The nodes of the chain are somewhere else from now on.
            Ok("move") => move_chain(),
            // The chain leads nowhere, until it moves.
            Ok("unlink") => CHAIN_ROOT.store(0, Relaxed),
            // The next thread to start takes long, and others that start wait for it.
            Ok("slow") => {
                SLOW.store(true, Relaxed);
                std::thread::spawn(|| {
                    loop {
                        BY_SLOW_THREADS.store(BY_SLOW_THREADS.load(Relaxed) + 1, Relaxed);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
            }
            // A thread that hides from debuggers writes `by_hidden_thread` from now on. Answers
            // once it has hidden.
            Ok("hide") => hidden::start(),
            // A thread waits until `go` is set, then in `wait_for_release` until `release`.
            Ok("wait") => {
                let running = Arc::new(Barrier::new(2));
                let runs = running.clone();
                std::thread::spawn(move || {
                    runs.wait();
                    while GO.load(Relaxed) == 0 {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    wait_for_release();
                });
                // Only once it runs, so that it is not one that starts when a test attaches.
                running.wait();
            }
            Ok("release") => {
                let event = HANDLE(EVENT.load(Relaxed) as *mut c_void);
                // SAFETY: the event is ours.
                unsafe { SetEvent(event) }.ok();
            }
            // A thread goes into `spin`, and stays.
            Ok("spin") => {
                #[allow(clippy::redundant_closure, reason = "`spin` is not a Rust function")]
                every(0, || spin());
                std::thread::sleep(Duration::from_millis(50));
            }
            // One of the busy threads stands still for ever, in the middle of its work.
            Ok("suspend") => {
                use std::os::windows::io::AsRawHandle;
                // SAFETY: a thread of ours, that holds no lock.
                unsafe { SuspendThread(HANDLE(busy.as_raw_handle())) };
            }
            _ => break,
        }
        show(guard, pattern);
    }
}
