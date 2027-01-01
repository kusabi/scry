//! Lua that assembles, runs code in the game, waits and goes on by timers. The game is this program.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, Session};
use scry_table::{NodeId, Place};
use std::time::{Duration, Instant};

const CODE: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// Attached to this program, with 64 bytes to change, and no questions.
fn start() -> (Session, Process, u64) {
    let mut s = Session::default();
    s.consent.rule = LuaRule::Always;
    s.apply(Action::Attach(std::process::id())).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(64, None).unwrap();
    process.write(at, &CODE).unwrap();
    (s, process, at)
}

fn add(s: &mut Session, on: &str, off: &str) -> NodeId {
    let text = format!("[ENABLE]\n{{$lua}}\n{on}\n[DISABLE]\n{{$lua}}\n{off}\n");
    s.apply(Action::AddWrittenScript { description: "Gold".into(), text, place: Place::Inside(None) }).unwrap();
    *s.table.all_entries().last().unwrap()
}

fn turn(s: &mut Session, entry: NodeId, on: bool) -> Result<(), String> {
    s.turn_error = None;
    s.apply(Action::Freeze { entry, on })?;
    let start = Instant::now();
    while s.is_turning() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        s.poll();
    }
    s.poll();
    s.turn_error.clone().map_or(Ok(()), Err)
}

/// Lets timers run until something is so.
fn until(s: &mut Session, is_so: impl Fn(&Session) -> bool) {
    let start = Instant::now();
    while !is_so(s) {
        assert!(start.elapsed() < Duration::from_secs(10), "it never happens: {:?}", s.messages);
        std::thread::sleep(Duration::from_millis(2));
        s.poll();
    }
}

#[test]
fn auto_assemble_is_put_back_even_when_the_cheat_forgets_to() {
    let (mut s, process, at) = start();
    let on = format!("assert(autoAssemble([[\n{at:X}:\ndb 9 9\n]]))");
    let entry = add(&mut s, &on, "");
    turn(&mut s, entry, true).unwrap();
    assert_eq!(process.read_vec(at, 3).unwrap(), [9, 9, 3]);
    turn(&mut s, entry, false).unwrap();
    assert_eq!(process.read_vec(at, 8).unwrap(), CODE);
}

#[test]
fn execute_code_returns_what_the_function_does() {
    let (mut s, process, at) = start();
    // mov rax,rcx; inc rax; ret
    let code = process.alloc(64, None).unwrap();
    process.write(code, &[0x48, 0x89, 0xC8, 0x48, 0xFF, 0xC0, 0xC3]).unwrap();
    let on = format!(
        "writeByte(0x{at:X}, executeCode(0x{code:X}, 41))\nsleep(20)\nsynchronize(function() writeByte(0x{:X}, 7) end)",
        at + 1
    );
    let entry = add(&mut s, &on, "");
    turn(&mut s, entry, true).unwrap();
    assert_eq!(process.read_vec(at, 2).unwrap(), [42, 7]);
    turn(&mut s, entry, false).unwrap();
}

#[test]
fn a_timer_runs_until_its_cheat_is_off_or_it_is_stopped() {
    let (mut s, process, at) = start();
    let on = format!(
        "local t = createTimer(getMainForm())\nt.Interval = 10\nt.OnTimer = function() writeByte(0x{at:X}, (readBytes(0x{at:X}, 1) + 1) % 256) end"
    );
    let entry = add(&mut s, &on, "");
    let now = || process.read_vec(at, 1).unwrap()[0];
    for stop in [true, false] {
        turn(&mut s, entry, true).unwrap();
        let before = now();
        until(&mut s, |_| now().wrapping_sub(before) > 3);
        if stop {
            until(&mut s, |s| s.timer(entry).is_some());
            s.apply(Action::StopTimers(entry)).unwrap();
            assert!(s.is_active(entry) && s.timer(entry).is_none());
        } else {
            turn(&mut s, entry, false).unwrap();
        }
        let after = now();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(2));
            s.poll();
        }
        assert_eq!(now(), after);
        if stop {
            turn(&mut s, entry, false).unwrap();
        }
    }
}
