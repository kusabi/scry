//! Compares the calls that we work out with what Windows makes of the same stack.
#![cfg(target_arch = "x86_64")]

use scry_core::Memory;
use scry_core::calls::{Call, How, callers, calls, function_start, start_instead};
use scry_core::moment::Moment;
use scry_core::process::{Module, Process};
use std::hint::black_box;
use std::mem::zeroed;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Threading::{ResumeThread, SuspendThread};

#[repr(C, align(16))]
struct Aligned(CONTEXT);

const STACK: usize = 4096;

fn work(depth: u32, seed: u64) -> f64 {
    let mut numbers: Vec<f64> = (0..20 + seed % 9).map(|i| ((i * seed) % 97) as f64).collect();
    numbers.sort_by(|a, b| b.total_cmp(a));
    let text = format!("{:.3} {:?}", numbers[0], numbers.last());
    let below = if depth > 0 { work(depth - 1, black_box(seed + 1)) } else { 0.0 };
    below + text.len() as f64 + numbers.iter().sum::<f64>().sqrt().sin()
}

/// The return addresses and where they are, by Windows itself. Nothing here may take memory: the thread that
/// stands still may hold the lock for it.
unsafe fn by_windows(context: &CONTEXT, out: &mut [(u64, u64); 64]) -> usize {
    let mut c = Aligned(*context);
    for (i, out) in out.iter_mut().enumerate() {
        unsafe {
            let mut base = 0;
            let entry = RtlLookupFunctionEntry(c.0.Rip, &mut base, std::ptr::null_mut());
            if entry.is_null() {
                if i > 0 {
                    return i;
                }
                c.0.Rip = *(c.0.Rsp as *const u64);
                c.0.Rsp += 8;
            } else {
                let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                RtlVirtualUnwind(0, base, c.0.Rip, entry, &mut c.0, &mut data, &mut frame, std::ptr::null_mut());
            }
        }
        if c.0.Rip == 0 {
            return i;
        }
        *out = (c.0.Rsp - 8, c.0.Rip);
    }
    out.len()
}

#[test]
fn calls_are_those_that_windows_finds() {
    let process = Process::open(std::process::id()).unwrap();
    static STOP: AtomicBool = AtomicBool::new(false);
    let thread = std::thread::spawn(|| {
        // So that there is stack left to copy, however little is in use.
        let room = black_box([0u8; 4 * STACK]);
        let mut seed = 1;
        while !STOP.load(Relaxed) {
            black_box(work((seed % 5) as u32, seed));
            seed += 1;
            black_box(&room);
        }
    });
    let handle = thread.as_raw_handle();
    let modules = process.modules().unwrap();
    let regions = process.regions();
    let is_code = |a: u64| regions.iter().any(|r| r.executable && a >= r.base && a - r.base < r.size);
    let (mut checked, mut deep, mut different) = (0, 0, Vec::new());
    for _ in 0..4000 {
        let mut context: Aligned = unsafe { zeroed() };
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        let mut moment = Moment::new(1);
        moment.stack = vec![0; STACK];
        let mut theirs = [(0, 0); 64];
        let count;
        unsafe {
            assert!(SuspendThread(handle) != u32::MAX);
            GetThreadContext(handle, &mut context.0);
            let ok = process.read(context.0.Rsp, &mut moment.stack);
            count = if ok { by_windows(&context.0, &mut theirs) } else { 0 };
            ResumeThread(handle);
        }
        std::thread::yield_now();
        if count == 0 {
            continue;
        }
        let c = &context.0;
        moment.ip = c.Rip;
        moment.registers = [
            c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14,
            c.R15,
        ];
        let expected: Vec<(usize, u64)> = theirs[..count]
            .iter()
            .map(|(at, to)| ((at - c.Rsp) as usize, *to))
            .take_while(|(at, _)| *at + 8 <= STACK)
            .collect();
        let ours: Vec<(usize, u64)> = calls(&process, &modules, true, &moment, is_code)
            .into_iter()
            .filter(|call| call.is_certain)
            .map(|call| (call.offset, call.returns_to))
            .collect();
        checked += 1;
        deep += (ours.len() > 4) as usize;
        if ours != expected {
            different.push((c.Rip, ours, expected));
        }
    }
    STOP.store(true, Relaxed);
    thread.join().unwrap();
    println!("{checked} stacks, {deep} of them deep");
    assert!(checked > 1000 && deep > 100, "{checked} {deep}");
    assert!(different.is_empty(), "{} of {checked}: {:X?}", different.len(), &different[..different.len().min(3)]);
}

#[inline(never)]
fn calls_work(seed: u64) -> f64 {
    black_box(work(black_box(2), seed) + 1.0)
}

#[test]
fn callers_are_functions() {
    let process = Process::open(std::process::id()).unwrap();
    let modules = process.modules().unwrap();
    let regions = process.regions();
    black_box(calls_work(black_box(3)));
    let (target, caller) = (black_box(work as fn(u32, u64) -> f64) as usize as u64, calls_work as *const () as u64);
    let found = callers(&process, &modules, &regions, None, true, target, &|| false);
    let is_from = |start: u64| found.iter().any(|c| c.function == Some(start) && c.how == How::Calls);
    assert!(is_from(target) && is_from(caller), "{target:X} {caller:X} {found:X?}");
    assert!(found.iter().any(|c| c.how == How::Names), "this test takes its address");

    assert_eq!(start_instead(&process, &modules, None, true, target), None);
    assert_eq!(start_instead(&process, &modules, None, true, target + 4), Some(target));
    // The compiler fills up with int3 between functions.
    let before = process.read_vec(target - 1, 1).unwrap()[0];
    if before == 0xcc && function_start(&process, &modules, target - 1).is_none() {
        assert_eq!(start_instead(&process, &modules, None, true, target - 1), Some(target));
    }
}

struct Code(Vec<u8>);

impl Memory for Code {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let at = address as usize - 0x1000;
        self.0.get(at..at + out.len()).map(|b| out.copy_from_slice(b)).is_some()
    }
}

#[test]
fn padding_is_no_start_in_a_32_bit_program() {
    for padding in [0xcc, 0x90, 0] {
        let mut code = vec![0x55; 0x40];
        code[0x13..0x20].fill(padding);
        let start = |at| start_instead(&Code(code.clone()), &[], None, false, at);
        // An odd number of zeros does not end where the code starts.
        let odd = if padding == 0 { 0x1014 } else { 0x1013 };
        assert_eq!((start(odd), start(0x1020), start(0x1011)), (Some(0x1020), None, None), "{padding:X}");
    }
}

#[test]
fn a_compiled_method_starts_where_it_says() {
    use scry_core::metadata::{Compiled, CompiledCode};
    let code = vec![0x55; 0x40];
    let compiled = CompiledCode::new(vec![Compiled { class: 0, token: 1, start: 0x1010, size: 0x20 }]);
    let start = |at| start_instead(&Code(code.clone()), &[], Some(&compiled), false, at);
    // In a 32-bit program, which has no tables, and a line inside the method is not a start.
    assert_eq!((start(0x1010), start(0x1018)), (None, Some(0x1010)));
}

/// A function may lie in pieces, and a jump from one of them back into it leaves the stack as it is. This once
/// lost all calls when a thread stood right before such a jump.
#[test]
fn a_jump_back_from_a_piece_of_a_function_is_no_return() {
    const BASE: u64 = 0x1000;
    let mut image = vec![0u8; 0x600];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    let words = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
    // The header says where the table is: a caller, the function and its piece.
    put(0x3c, &words(&[0x40]));
    put(0x40 + 160, &words(&[0x100, 36]));
    put(0x100, &words(&[0x200, 0x220, 0x130, 0x300, 0x340, 0x140, 0x400, 0x405, 0x150]));
    // The caller and the function take 0x28 bytes of the stack. The piece goes by the entry of the function.
    let takes = [1, 4, 1, 0, 4, 0x42, 0, 0];
    put(0x130, &takes);
    put(0x140, &takes);
    put(0x150, &[0x21, 0, 0, 0]);
    put(0x154, &words(&[0x300, 0x340, 0x140]));
    // jmp back into the function
    put(0x400, &[0xe9]);
    put(0x401, &(0x310i32 - 0x405).to_le_bytes());
    let modules = [Module { name: "made up".into(), path: String::new(), base: BASE, size: 0x600 }];
    let mut moment = Moment::new(1);
    moment.ip = BASE + 0x400;
    moment.registers[4] = 0x9000;
    moment.stack = vec![0; 0x60];
    moment.stack[0x28..0x30].copy_from_slice(&(BASE + 0x210).to_le_bytes());
    let found = calls(&Code(image), &modules, true, &moment, |a| a >= BASE);
    assert_eq!(found, [Call { offset: 0x28, returns_to: BASE + 0x210, is_certain: true }]);
}
