use scry_core::Memory;
use scry_core::calls::function_start;
use scry_core::code::Disassembler;
use scry_core::origin::{self, Origin, Why};
use scry_core::process::{Process, Region};
use scry_core::starts::Start;
use std::sync::Arc;
use std::time::Instant;

struct Code(Vec<u8>);

impl Memory for Code {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let Some(at) = address.checked_sub(0x1000) else { return false };
        self.0.get(at as usize..at as usize + out.len()).map(|b| out.copy_from_slice(b)).is_some()
    }
}

fn code(parts: &[(usize, &[u8])]) -> Code {
    let mut bytes = vec![0x40; 0x1000];
    for (at, part) in parts {
        bytes[*at..at + part.len()].copy_from_slice(part);
    }
    Code(bytes)
}

/// Lines, guessed starts and padding, all counted from 1000.
fn page(code: &Code, from: u64) -> (Vec<u64>, Vec<u64>, Vec<u64>) {
    let (lines, marks) = Disassembler::new(false, Arc::default()).page(code, 0x1000 + from, 0, 60);
    let lines: Vec<u64> = lines.iter().map(|l| l.address).collect();
    let only = |wanted: &dyn Fn(u64) -> bool| lines.iter().filter(|a| wanted(**a)).map(|a| a - 0x1000).collect();
    (only(&|_| true), only(&|a| marks.start(a) == Some(Start::Guessed)), only(&|a| marks.is_padding(a)))
}

#[test]
fn starts_are_guessed_from_what_lies_between() {
    // ret, then an odd number of zeros: read on from there, the last one would swallow the first line.
    let zeros = code(&[(0x1c, &[0xc3, 0, 0, 0]), (0x20, &[0x55, 0x89, 0xe5])]);
    let (lines, starts, padding) = page(&zeros, 0x10);
    assert!(lines.contains(&0x20) && lines.contains(&0x21), "{lines:x?}");
    assert_eq!((starts, padding), (vec![0x20], vec![0x1d, 0x1f]));
    // The same from the middle of it.
    assert_eq!((page(&zeros, 0x1f).1, page(&zeros, 0x1f).2), (vec![0x20], vec![0x1f]));

    // Where code runs on, a nop is code.
    let nops: &[u8] = &[0x90, 0x66, 0x90];
    let runs_on = code(&[(0x1d, nops), (0x20, &[0x55])]);
    assert_eq!((page(&runs_on, 0x10).1, page(&runs_on, 0x1d).2), (Vec::<u64>::new(), Vec::<u64>::new()));
    let ends = code(&[(0x1c, &[0xc3]), (0x1d, nops), (0x20, &[0x55])]);
    assert_eq!((page(&ends, 0x10).1, page(&ends, 0x1e).2), (vec![0x20], vec![0x1e]));
    // A loop that starts with a jump to its condition.
    let in_loop = code(&[(0x1b, &[0xeb, 0x10]), (0x1d, nops), (0x20, &[0x55])]);
    assert_eq!((page(&in_loop, 0x10).1, page(&in_loop, 0x1d).1), (Vec::<u64>::new(), Vec::<u64>::new()));
    // Not where functions usually start.
    let odd = code(&[(0x18, &[0xc3, 0xcc, 0xcc]), (0x1b, &[0x55])]);
    assert_eq!((page(&odd, 0x10).1, page(&odd, 0x10).2), (vec![], vec![0x19, 0x1a]));
}

#[test]
fn compiled_methods_replace_guesses_inside_them() {
    // A method from 0x20 to 0x40 with a guessed start in the middle, after a ret and zeros.
    let method = code(&[
        (0x18, &[0xc3, 0, 0, 0, 0, 0, 0, 0]),
        (0x20, &[0x55, 0x89, 0xe5]),
        (0x2c, &[0xc3, 0, 0, 0]),
        (0x30, &[0x55, 0x89, 0xe5]),
    ]);
    let (lines, mut marks) = Disassembler::new(false, Arc::default()).page(&method, 0x1010, 0, 60);
    assert_eq!(marks.start(0x1030), Some(Start::Guessed));
    marks.known([(0x1020, 0x1040)]);
    assert_eq!((marks.start(0x1020), marks.start(0x1030)), (Some(Start::Certain), None));
    assert!(!lines.is_empty());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn starts_are_those_of_the_tables() {
    let process = Process::open(std::process::id()).unwrap();
    let modules = Arc::new(process.modules().unwrap());
    let mut d = Disassembler::new(true, modules.clone());
    let here = function_start(&process, &modules, starts_are_those_of_the_tables as *const () as u64).unwrap();
    let mut at = here;
    let (mut certain, mut padding, mut time) = (0, 0, std::time::Duration::ZERO);
    for _ in 0..200 {
        let before = Instant::now();
        let (lines, marks) = d.page(&process, at, 0, 50);
        time += before.elapsed();
        for line in &lines {
            let start = function_start(&process, &modules, line.address);
            let is_start = start == Some(line.address);
            assert_eq!(marks.start(line.address) == Some(Start::Certain), is_start, "{:X}", line.address);
            assert!(!marks.is_padding(line.address) || start.is_none(), "{:X} is code", line.address);
            // None is swallowed by the line above it.
            for inside in 1..line.bytes.len() as u64 {
                let inside = line.address + inside;
                assert_ne!(function_start(&process, &modules, inside), Some(inside));
            }
            certain += is_start as usize;
            padding += marks.is_padding(line.address) as usize;
        }
        at = lines.last().unwrap().address;
    }
    println!("{certain} starts, {padding} lines of padding, {:?} for a page", time / 200);
    assert!(certain > 20 && padding > 20, "{certain} {padding}");
}

fn region() -> Vec<Region> {
    vec![Region { base: 0x1000, size: 0x1000, writable: true, executable: true, mapped: false }]
}

fn guess(memory: &Code, at: u64) -> (Option<Origin>, Option<Origin>) {
    let (modules, regions) = (Arc::default(), region());
    let code = origin::Code { memory, modules: &modules, regions: &regions, compiled: None, is_64: false };
    (code.near(0x1000 + at, &|| false), code.origin(0x1000 + at, &|| false))
}

fn found(at: u64, why: Why) -> Option<Origin> {
    Some(Origin { start: 0x1000 + at, why })
}

#[test]
fn a_function_is_found_by_the_gap_before_it_and_by_calls() {
    // Two functions: one after a gap, one right after its ret. The second is called twice, from elsewhere.
    let calls: &[u8] = &[0xe8, 0xb1, 0xff, 0xff, 0xff, 0xe8, 0xac, 0xff, 0xff, 0xff];
    let two = code(&[(0x1c, &[0xc3, 0xcc, 0xcc, 0xcc]), (0x35, &[0xc3]), (0x80, calls)]);
    assert_eq!(guess(&two, 0x25), (found(0x20, Why::Gap), found(0x20, Why::Gap)));
    assert_eq!(guess(&two, 0x40), (found(0x20, Why::Gap), found(0x36, Why::Called(2))));
    // A line between two functions belongs to neither.
    assert_eq!(guess(&two, 0x1e), (None, None));
    // Called, but the code above runs on into it: some bytes that only look like a call.
    let odd = code(&[(0x1c, &[0xc3, 0xcc, 0xcc, 0xcc]), (0x80, calls)]);
    assert_eq!(guess(&odd, 0x40).1, found(0x20, Why::Gap));
    let both = code(&[(0x1c, &[0xc3, 0xcc, 0xcc, 0xcc]), (0x80, &[0xe8, 0x9b, 0xff, 0xff, 0xff])]);
    assert_eq!(guess(&both, 0x40).1, found(0x20, Why::Both(1)));
    // Nothing but the start of this memory, as for code made at run time.
    assert_eq!(guess(&code(&[]), 0x40).1, found(0, Why::First));
}

#[test]
fn what_is_inside_a_function_gets_no_mark() {
    let nops: &[u8] = &[0xc3, 0x90, 0x66, 0x90];
    let plain = code(&[(0x1c, nops)]);
    assert_eq!(page(&plain, 0x10).1, vec![0x20]);
    // je 28, over the ret. And the other way round: jne 14, from below.
    for jump in [(0x12, &[0x74, 0x14][..]), (0x30, &[0x75, 0xe2])] {
        assert_eq!(page(&code(&[(0x1c, nops), jump]), 0x10).1, Vec::<u64>::new(), "{jump:x?}");
    }
    // The numbers that a switch jumps by.
    let table = code(&[(0x1c, nops), (0x20, &[0xd4, 0, 0, 0, 0x1a, 1, 0, 0])]);
    assert_eq!(page(&table, 0x10).1, Vec::<u64>::new());
    // No gap, but it begins as functions do.
    let begins = code(&[(0x1b, &[0xc3, 0x55, 0x89, 0xe5])]);
    assert_eq!(page(&begins, 0x10).1, vec![0x1c]);
}

#[test]
fn a_start_that_was_typed_is_looked_at() {
    let memory = code(&[(0x1c, &[0xc3, 0xcc, 0xcc, 0xcc]), (0x30, &[0xb8, 0, 0, 0, 0]), (0x60, &[0x0f, 0xff, 0xff])]);
    let (modules, regions) = (Arc::default(), region());
    let code = origin::Code { memory: &memory, modules: &modules, regions: &regions, compiled: None, is_64: false };
    let check = |start: u64| code.check(0x1000 + start, 0x1050, Some(0x1020)).map(|doubt| doubt.unwrap_or_default());
    assert_eq!(check(0x20), Ok(String::new()));
    for (start, doubt) in [(0x58, "after the line"), (0x1e, "fill the room"), (0x32, "middle"), (0x40, "goes on")] {
        assert!(check(start).as_ref().is_ok_and(|d| d.contains(doubt)), "{start:x} {:?}", check(start));
    }
    assert!(check(0x5000).unwrap_err().contains("no code"));
}

/// As if the program had no tables, against what they say.
#[cfg(target_arch = "x86_64")]
#[test]
fn most_guesses_are_right() {
    let process = Process::open(std::process::id()).unwrap();
    let modules = Arc::new(process.modules().unwrap());
    let here = function_start(&process, &modules, most_guesses_are_right as *const () as u64).unwrap();
    let regions: Vec<Region> =
        process.regions().into_iter().filter(|r| r.base <= here && here - r.base < r.size).collect();
    let none = Arc::default();
    let code = origin::Code { memory: &process, modules: &none, regions: &regions, compiled: None, is_64: true };
    let mut d = Disassembler::new(true, modules.clone());
    let (mut right, mut all) = (0, 0);
    let lines = d.lines(&process, here, 6000);
    for line in lines.iter().step_by(80) {
        let Some(start) = function_start(&process, &modules, line.address) else { continue };
        all += 1;
        right += code.origin(line.address, &|| false).is_some_and(|o| o.start == start) as usize;
    }
    println!("{right} of {all}");
    assert!(all > 30 && right * 10 >= all * 8, "{right} of {all}");
}
