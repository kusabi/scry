//! Functions of the game run with values, and what they return comes back.

use scry_core::Memory;
use scry_core::call::{Arg, Call};
use scry_core::process::Process;
use std::sync::Arc;
use std::time::Duration;

const LONG: Duration = Duration::from_secs(10);

extern "system" fn sum(a: u64, b: f32, c: f64, d: u64, e: u64, f: f64) -> u64 {
    a * 1_000_000 + b as u64 * 100_000 + c as u64 * 10_000 + d * 1000 + e * 100 + f as u64
}

unsafe extern "system" fn length(text: *const u8, more: u64) -> u64 {
    (0..).take_while(|i| unsafe { *text.add(*i) } != 0).count() as u64 + more
}

extern "system" fn wait(ms: u64) -> u64 {
    std::thread::sleep(Duration::from_millis(ms));
    ms
}

fn own() -> Arc<Process> {
    Arc::new(Process::open(std::process::id()).unwrap())
}

#[test]
fn a_function_gets_all_kinds_of_values() {
    let process = own();
    let run = |at: usize, args: &[Arg]| {
        let call = Call::start(&process, at as u64, args).unwrap();
        assert!(call.wait(LONG));
        call.result().unwrap()
    };
    let args = [Arg::Number(7), Arg::Float(6.0), Arg::Double(5.0), Arg::Number(4), Arg::Number(3), Arg::Double(21.0)];
    assert_eq!(run(sum as *const () as usize, &args), 7_654_321);
    let text = Arg::Bytes(b"seven of 9\0".to_vec());
    assert_eq!(run(length as *const () as usize, &[text, Arg::Number(1 << 40)]), (1 << 40) + 10);
    // Nothing that is not code: that would end the game.
    let data = Box::new(5u64);
    assert!(Call::start(&process, &raw const *data as u64, &[]).is_err());
    assert!(Call::start(&process, 0, &[]).is_err());
}

#[test]
fn one_that_takes_long_keeps_its_memory() {
    let process = own();
    let call = Call::start(&process, wait as *const () as usize as u64, &[Arg::Number(300)]).unwrap();
    assert!(!call.wait(Duration::from_millis(20)) && call.result().is_none());
    assert!(call.wait(LONG));
    assert_eq!(call.result(), Some(300));
}

/// A program of 32 bits that is there with every Windows.
#[test]
fn a_32_bit_game_too() {
    let mut other = std::process::Command::new(r"C:\Windows\SysWOW64\cmd.exe");
    let mut other =
        other.arg("/k").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let process = Arc::new(Process::open(other.id()).unwrap());
    assert!(!process.is_64);
    let at = process.alloc(64, None).unwrap();
    // mov eax,[esp+4]; add eax,[esp+8]; add eax,[esp+10]; first as one that leaves its values, then as one that
    // takes them off.
    let body = [0x8b, 0x44, 0x24, 4, 0x03, 0x44, 0x24, 8, 0x03, 0x44, 0x24, 0x10];
    for end in [&[0xc3][..], &[0xc2, 0x10, 0]] {
        process.write(at, &[&body[..], end].concat()).unwrap();
        // The upper half of 2.0 is 40000000.
        let args = [Arg::Number(5), Arg::Number(6), Arg::Double(2.0)];
        let call = Call::start(&process, at, &args).unwrap();
        assert!(call.wait(LONG));
        assert_eq!(call.result(), Some(0x4000_000b));
    }
    assert!(process.read_vec(at, 1).is_some());
    other.kill().unwrap();
    other.wait().unwrap();
}
