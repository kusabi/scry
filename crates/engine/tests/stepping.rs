//! Steps of the stopped testbed, and giving them up: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::*;
use scry_protocol::{Access, Address, BreakKind, DebuggerState, PausedRow, Reply, Request, StepKind, ValueType};
use scry_testbed::Testbed;
use std::time::{Duration, Instant};

fn step(engine: &Engine, kind: StepKind) -> PausedRow {
    ask(engine, Request::Step { kind });
    stopped(engine).paused.unwrap()
}

/// The instruction at an address, as text, and its length.
fn line(engine: &Engine, address: Address) -> (String, u64) {
    let request = Request::Disassemble { address, before: 0, count: 1 };
    match ask(engine, request) {
        Reply::Disassemble(lines) => (lines[0].text.clone(), lines[0].bytes.len() as u64 / 2),
        other => panic!("{other:?}"),
    }
}

fn sp(engine: &Engine) -> String {
    register(&registers(engine), "rsp")
}

/// Steps over everything until a call is next. Gives where it is, and its length.
fn walk_to_call(engine: &Engine, mut at: PausedRow) -> (PausedRow, u64) {
    for _ in 0..20 {
        let (text, length) = line(engine, at.address);
        if text.starts_with("call") {
            return (at, length);
        }
        let thread = at.thread;
        at = step(engine, StepKind::Over);
        assert_eq!(at.thread, thread);
    }
    panic!("no call");
}

#[test]
#[ignore = "needs the testbed"]
fn steps_go_into_over_and_out_and_run_to_a_line() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let (outer, inner) = (testbed.address("outer"), testbed.address("inner"));
    let id = add(&engine, outer, BreakKind::Code);
    let first = stopped(&engine).paused.unwrap();
    assert_eq!(first.address.0, outer);
    let thread = first.thread;

    // Over a call: the next line, with the stack as it was, and the call has run.
    let (call, length) = walk_to_call(&engine, first);
    let (before, back) = (sp(&engine), call.address.0 + length);
    let over = step(&engine, StepKind::Over);
    assert_eq!((over.thread, over.address.0), (thread, back));
    assert_eq!(sp(&engine), before);

    // Into it, and out of it again: at the line after the call, as if it had returned.
    engine.handle(Request::Continue).unwrap();
    let (call, _) = walk_to_call(&engine, stopped(&engine).paused.unwrap());
    assert_eq!(call.address, Address(back - length));
    let into = step(&engine, StepKind::Into);
    assert_eq!((into.thread, into.address.0), (thread, inner));
    let out = step(&engine, StepKind::Out);
    assert_eq!((out.thread, out.address.0), (thread, back));
    assert_eq!(sp(&engine), before);

    // Run to a line, from the top of the function.
    engine.handle(Request::Continue).unwrap();
    assert_eq!(stopped(&engine).paused.unwrap().address.0, outer);
    let address = Address(back);
    ask(&engine, Request::RunTo { address });
    let there = stopped(&engine).paused.unwrap();
    assert_eq!((there.thread, there.address.0), (thread, back));

    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
    // Nothing is left in the processor.
    assert_eq!(status(&engine).slots_used, 0);
    engine.close(true);
}

/// A thread of the testbed that stands at the top of `wait_for_release`, stopped.
fn start_waiter(engine: &Engine, testbed: &mut Testbed) -> u64 {
    testbed.tell("wait");
    let id = add(engine, testbed.address("wait_for_release"), BreakKind::Code);
    // Its thread has waited for this.
    let go = Address(testbed.address("go"));
    let write = Request::Write { address: go, kind: Some(ValueType::Int), value: "1".into(), length: None };
    ask(engine, write);
    stopped(engine);
    id
}

/// Steps until one does not end, as the thread waits for something. That takes a good number.
fn step_until_it_waits(engine: &Engine, kind: StepKind) {
    for _ in 0..800 {
        ask(engine, Request::Step { kind });
        let start = Instant::now();
        loop {
            if status(engine).paused.is_some() {
                break;
            }
            if start.elapsed() > Duration::from_millis(250) {
                assert_eq!(status(engine).debugger, Some(DebuggerState::Stepping));
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    panic!("it never waited");
}

fn wait_for_the_wait_to_end(testbed: &mut Testbed) {
    testbed.tell("release");
    let start = Instant::now();
    while testbed.value("waited") != "1" {
        let waited = start.elapsed() < Duration::from_secs(5);
        assert!(waited, "the wait does not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn watch_calm(engine: &Engine, testbed: &Testbed) {
    let address = Address(testbed.address("calm"));
    let access = Access::Write;
    let size = 4;
    ask(engine, Request::Watch { address, size, access });
}

/// A thread that waits for something never ends its step. Going on gives it up, and the trap
/// that the step left behind is not handed to the program when the wait is over.
#[test]
#[ignore = "needs the testbed"]
fn a_step_into_a_wait_is_given_up() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    // So that the debugger stays, and sees the trap of the step when it comes.
    watch_calm(&engine, &testbed);
    start_waiter(&engine, &mut testbed);
    step_until_it_waits(&engine, StepKind::Into);
    assert!(status(&engine).paused.is_none());

    engine.handle(Request::Continue).unwrap();
    assert_eq!(status(&engine).debugger, Some(DebuggerState::Attached));
    wait_for_the_wait_to_end(&mut testbed);
    testbed.is_well();
    assert!(status(&engine).paused.is_none());
    engine.close(true);
    testbed.is_well();
}

/// A step over a call that waits: its place in the processor goes with it.
#[test]
#[ignore = "needs the testbed"]
fn a_step_over_a_wait_is_given_up() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    watch_calm(&engine, &testbed);
    start_waiter(&engine, &mut testbed);
    step_until_it_waits(&engine, StepKind::Over);
    // The breakpoint and the watch, and in the processor, too, the place of the step.
    assert_eq!(status(&engine).slots_used, 2);
    // Nobody writes there.
    let still = testbed.address("texts");
    let more = |offset, kind| {
        let request = Request::AddBreakpoint { address: Address(still + offset), size: 4, kind, condition: None };
        engine.handle(request)
    };
    assert!(more(0, BreakKind::Written).is_ok() && more(4, BreakKind::Written).is_err());

    engine.handle(Request::Continue).unwrap();
    // The place of the step is free again.
    assert!(more(4, BreakKind::Written).is_ok());
    wait_for_the_wait_to_end(&mut testbed);
    // It went on past the place, which stops nobody any more.
    testbed.is_well();
    assert!(status(&engine).paused.is_none());
    engine.close(true);
}

#[test]
#[ignore = "needs the testbed"]
fn leaving_with_a_step_under_way_leaves_the_program_running() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    start_waiter(&engine, &mut testbed);
    step_until_it_waits(&engine, StepKind::Into);
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    wait_for_the_wait_to_end(&mut testbed);
    engine.close(true);
    testbed.is_well();
}
