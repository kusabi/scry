//! Registers and stack of the stopped testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::*;
use scry_protocol::{Address, BreakKind, Request};
use scry_testbed::Testbed;

fn stack(engine: &Engine) -> Vec<scry_protocol::FrameRow> {
    match ask(engine, Request::Stack { count: 50 }) {
        scry_protocol::Reply::Stack(rows) => rows,
        other => panic!("{other:?}"),
    }
}

fn set(engine: &Engine, name: &str, value: &str) {
    let (name, value) = (name.to_string(), value.to_string());
    ask(engine, Request::SetRegister { name, value });
}

#[test]
#[ignore = "needs the testbed"]
fn a_stopped_program_shows_its_registers_and_stack() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let tick = testbed.address("tick");
    // Nothing to see while it runs.
    assert!(engine.handle(Request::Registers).is_err());
    let id = add(&engine, tick, BreakKind::Code);
    let paused = stopped(&engine).paused.unwrap();

    let view = registers(&engine);
    assert_eq!(view.thread, paused.thread);
    assert_eq!(register(&view, "rip"), format!("{tick:016X}"));
    let counts = (view.general.len(), view.x87.len(), view.vector.len());
    assert_eq!(counts, (17, 8, 16));
    assert_eq!(view.vector[0].singles.len(), 4);

    // Exact, from the unwind tables: each call is further up, and it ends at the thread's start.
    let rows = stack(&engine);
    assert_eq!(rows[0].address.0, tick);
    assert!(rows.len() >= 3 && rows.iter().all(|r| r.exact), "{rows:?}");
    let place = rows[1].location.as_deref().unwrap();
    assert!(place.starts_with("scry-testbed"), "{place}");
    assert!(rows.windows(2).all(|w| w[0].sp.0 < w[1].sp.0));
    let last = rows.last().unwrap();
    let name = last.name.as_deref().unwrap_or("");
    assert!(name.contains("RtlUserThreadStart"), "{last:?}");

    // Changes read back, the processor flags and the floating-point ones too.
    set(&engine, "r11", "1234");
    set(&engine, "zf", "1");
    set(&engine, "xmm4", "3f800000000000000000000040000000");
    set(&engine, "st3", "2.5");
    let view = registers(&engine);
    assert_eq!(register(&view, "r11"), "0000000000001234");
    assert!(view.bits.iter().any(|b| b.name == "zf" && b.set));
    assert_eq!(view.vector[4].singles, ["2", "0", "0", "1"]);
    assert_eq!(view.x87[3].doubles, ["2.5"]);
    set(&engine, "zf", "0");
    let flags = registers(&engine).bits;
    assert!(flags.iter().any(|b| b.name == "zf" && !b.set));
    let (name, value) = ("tf".to_string(), "1".to_string());
    assert!(engine.handle(Request::SetRegister { name, value }).is_err());
    let (name, value) = ("rax".to_string(), "zz".to_string());
    assert!(engine.handle(Request::SetRegister { name, value }).is_err());

    // The next line to run: return from the call at once, without running it.
    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    set(&engine, "rsp", &format!("{:X}", rows[1].sp.0));
    let next = rows[1].address;
    ask(&engine, Request::SetNextLine { address: next });
    assert_eq!(status(&engine).paused.unwrap().address, next);
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
    assert!(engine.handle(Request::Registers).is_err());
}

/// Where the tables lead nowhere, the stack is searched, and the rows say it is a guess.
#[test]
#[ignore = "needs the testbed"]
fn a_stack_that_cannot_be_unwound_is_guessed() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let tick = testbed.address("tick");
    let id = add(&engine, tick, BreakKind::Code);
    stopped(&engine);
    let exact = stack(&engine);
    // As if the thread were in memory that belongs to no module.
    let nowhere = Address(testbed.address("pattern"));
    ask(&engine, Request::SetNextLine { address: nowhere });
    let guessed = stack(&engine);
    let rest_guessed = guessed[1..].iter().all(|r| !r.exact);
    assert!(guessed[0].exact && rest_guessed, "{guessed:?}");
    assert_eq!(guessed[1].address, exact[1].address);
    // Back, or the program would run into data.
    let address = Address(tick);
    ask(&engine, Request::SetNextLine { address });
    engine.handle(Request::RemoveBreakpoint { id }).unwrap();
    engine.handle(Request::Continue).unwrap();
    testbed.is_well();
}
