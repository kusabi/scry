//! Stopping the testbed through the session, and leaving it while it stands: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::*;
use scry_core::{Memory, process::Process};
use scry_protocol::{Address, BreakKind, DebuggerState, Request};
use scry_testbed::Testbed;
use std::time::{Duration, Instant};

fn stands_still(testbed: &Testbed) -> bool {
    let read = || {
        let process = Process::open(testbed.pid()).unwrap();
        let mut bytes = [0; 4];
        assert!(process.read(testbed.address("calm"), &mut bytes));
        bytes
    };
    let before = read();
    std::thread::sleep(Duration::from_millis(80));
    read() == before
}

#[test]
#[ignore = "needs the testbed"]
fn a_breakpoint_of_code_stops_and_goes_on() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let tick = testbed.address("tick");
    let id = add(&engine, tick, BreakKind::Code);

    let first = stopped(&engine);
    let paused = first.paused.unwrap();
    assert_eq!((paused.address.0, paused.breakpoint), (tick, Some(id)));
    assert_eq!(first.debugger, Some(DebuggerState::Paused));
    assert_eq!(first.slots_used, 1);
    assert!(first.breakpoints[0].enabled && first.breakpoints[0].hits >= 1);
    assert!(stands_still(&testbed));

    // Off, and it goes on for good.
    engine.handle(Request::SetBreakpoint { id, enabled: false }).unwrap();
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
    let after = status(&engine);
    assert!(after.paused.is_none() && after.slots_used == 0);
    assert!(!after.breakpoints[0].enabled);

    // On again, and removed while it stands.
    engine.handle(Request::SetBreakpoint { id, enabled: true }).unwrap();
    stopped(&engine);
    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
    assert!(status(&engine).breakpoints.is_empty());
}

#[test]
#[ignore = "needs the testbed"]
fn detaching_while_stopped_leaves_the_program_running() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    add(&engine, testbed.address("calm"), BreakKind::Written);
    let paused = stopped(&engine).paused.unwrap();
    assert!(paused.breakpoint.is_some());
    assert!(stands_still(&testbed));
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    testbed.is_well();

    // Also with a pause, without any breakpoint, and ended as the engine does.
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    engine.handle(Request::Pause).unwrap();
    stopped(&engine);
    assert_eq!(status(&engine).debugger, Some(DebuggerState::Paused));
    assert!(stands_still(&testbed));
    engine.close(true);
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn the_last_client_going_away_lets_the_program_go() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    add(&engine, testbed.address("tick"), BreakKind::Code);
    stopped(&engine);
    engine.handle(Request::RemoveBreakpoint { id: 1 }).unwrap();
    engine.no_clients();
    assert!(status(&engine).paused.is_none());
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn watches_and_breakpoints_share_four_places() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    for i in 0..4 {
        add(&engine, testbed.address("cells") + 4 * i, BreakKind::Accessed);
    }
    // The same again is the same one.
    add(&engine, testbed.address("cells"), BreakKind::Accessed);
    assert_eq!(status(&engine).breakpoints.len(), 4);
    let fifth = engine.handle(Request::AddBreakpoint {
        address: Address(testbed.address("gold")),
        size: 4,
        kind: BreakKind::Written,
        condition: None,
    });
    assert!(fifth.is_err());
    // The debugger sets them in its own time.
    let start = Instant::now();
    while status(&engine).slots_used != 4 {
        assert!(start.elapsed() < Duration::from_secs(5), "{}", status(&engine).slots_used);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Its first instruction runs 8 times each time round, with 8 down to 1 in rdx and the cells in
/// rcx. Gold is 7A69 until Enter.
#[test]
#[ignore = "needs the testbed"]
fn a_condition_decides_which_hits_stop() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let (hurt, cells, gold) = (testbed.address("hurt"), testbed.address("cells"), testbed.address("gold"));
    for never in ["rdx == 9", &format!("rdx == 8 and dword [{gold:x}] == 1")] {
        let id = add_when(&engine, hurt, BreakKind::Code, Some(never)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let now = status(&engine);
        assert!(now.paused.is_none());
        assert_eq!(now.breakpoints[0].condition.as_deref(), Some(never));
        engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    }

    let holds = format!("rdx == 8 and rcx == {cells:x} and dword [{gold:x}] == 7a69");
    let id = add_when(&engine, hurt, BreakKind::Code, Some(&holds)).unwrap();
    let paused = stopped(&engine).paused.unwrap();
    assert_eq!((paused.address.0, paused.breakpoint), (hurt, Some(id)));

    // Changed while it is on, and then taken away.
    let set = |condition: Option<&str>| {
        let condition = condition.map(str::to_string);
        engine.handle(Request::SetCondition { id, condition })
    };
    // Changed before it goes on: the old condition holds again at once, and would stop it first.
    set(Some("rdx == 9")).unwrap();
    engine.handle(Request::Continue).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(status(&engine).paused.is_none());
    assert!(set(Some("rdx == nope")).is_err());
    set(None).unwrap();
    stopped(&engine);
    assert_eq!(status(&engine).breakpoints[0].condition, None);
    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn a_stop_keeps_its_breakpoint_when_that_is_set_again() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let id = add(&engine, testbed.address("tick"), BreakKind::Code);
    stopped(&engine);
    let named = || status(&engine).paused.unwrap().breakpoint;

    // Each of these gives it a new watch in the processor, or none.
    for condition in [Some("rip != 0".to_string()), None] {
        engine.handle(Request::SetCondition { id, condition }).unwrap();
        assert_eq!(named(), Some(id));
    }
    for enabled in [false, true] {
        engine.handle(Request::SetBreakpoint { id, enabled }).unwrap();
        assert_eq!(named(), Some(id));
    }

    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    assert_eq!(named(), None);
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn a_mistake_in_a_condition_is_said_and_sets_nothing() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let hurt = testbed.address("hurt");
    let check = |condition: &str| {
        let condition = condition.to_string();
        engine.handle(Request::CheckCondition { condition })
    };
    assert!(check("rcx == [\"scry-testbed.exe\"+10]").is_ok());
    let said = check("rcx == nope").unwrap_err().to_string();
    assert!(said.contains("nope"), "{said}");
    assert!(check("rcx ==").is_err() && check("[rcx").is_err());

    let said = add_when(&engine, hurt, BreakKind::Code, Some("rax + 1")).unwrap_err();
    assert!(!said.is_empty());
    let now = status(&engine);
    assert!(now.breakpoints.is_empty() && now.slots_used == 0);
}

#[test]
#[ignore = "needs the testbed"]
fn a_condition_that_is_never_true_lets_a_busy_program_run() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    // Written by two threads as fast as they can, and never with this instruction pointer.
    let busy = testbed.address("busy");
    add_when(&engine, busy, BreakKind::Written, Some("rip == 1")).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let now = status(&engine);
    assert!(now.paused.is_none());
    testbed.is_well();
}
