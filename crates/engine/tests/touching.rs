//! What an instruction found by a watch worked with, and the places that one instruction works
//! on, on the testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::*;
use scry_protocol::{Access, Address, DebuggerState, ReachedRow, Reply, Request, Rows, TouchRow, TouchView};
use scry_testbed::Testbed;
use std::time::{Duration, Instant};

fn touch(engine: &Engine, watch: u64, row: &TouchRow) -> TouchView {
    match ask(engine, Request::Touch { watch, next: row.next }) {
        Reply::Touch(view) => view,
        other => panic!("{other:?}"),
    }
}

/// Waits until the watch found something.
fn found(engine: &Engine, id: u64) -> TouchRow {
    let start = Instant::now();
    loop {
        let watches = status(engine).watches;
        if let Some(row) = watches.iter().find(|w| w.id == id).and_then(|w| w.found.first()) {
            return row.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(5), "nothing found");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn check(view: &TouchView, row: &TouchRow, calm: u64) {
    // The registers of the thread right after the write, and where it went on.
    assert_eq!(view.registers.general.len(), 17);
    assert_eq!(view.registers.vector.len(), 16);
    let rip = view.registers.general.last().unwrap();
    let rip = u64::from_str_radix(&rip.hex, 16).unwrap();
    assert!((1..16).contains(&(rip - row.next.0)), "{rip:X}");

    // The calls that led there, from the copy: the first is where the thread stands.
    let frames = &view.frames;
    assert_eq!(frames[0].address.0, rip);
    assert!(frames.len() >= 2, "{frames:?}");
    assert!(frames.windows(2).all(|w| w[0].sp.0 < w[1].sp.0), "{frames:?}");
    let place = frames[1].location.as_deref().unwrap_or("");
    assert!(place.starts_with("scry-testbed"), "{frames:?}");

    // What it wrote, and what is there.
    let own = view.operands.iter().find(|o| o.address.0 == calm);
    let own = own.unwrap_or_else(|| panic!("{:?}", view.operands));
    assert!(own.written && own.size == 4 && own.value.is_some());
}

fn rows(engine: &Engine, watch: u64) -> Vec<ReachedRow> {
    let rows = Rows { from: 0, count: 100 };
    match ask(engine, Request::Reached { watch, rows }) {
        Reply::Reached(rows) => rows,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs the testbed"]
fn the_places_an_instruction_works_on_are_collected() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let (hurt, cells) = (testbed.address("hurt"), testbed.address("cells"));
    // `hurt` lowers eight values with one instruction.
    let Reply::Watch(id) = ask(&engine, Request::Collect { address: Address(hurt) }) else {
        panic!("no watch");
    };
    let start = Instant::now();
    let collected = loop {
        let watches = status(&engine).watches;
        let watch = watches.into_iter().find(|w| w.id == id).unwrap();
        let found = watch.collected.unwrap();
        if found.count >= 8 && watch.found.first().is_some_and(|f| f.count >= 20) {
            break found;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{found:?}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((collected.count, collected.full), (8, false));

    let mut places: Vec<_> = rows(&engine, id).into_iter().collect();
    places.sort_by_key(|r| r.address.0);
    let wanted: Vec<_> = (0..8).map(|i| cells + 4 * i).collect();
    assert_eq!(places.iter().map(|r| r.address.0).collect::<Vec<_>>(), wanted);
    assert!(places.iter().all(|r| r.read && r.written && r.size == 4));
    // Run so often that it rests in between, so the counts are low and uneven.
    assert!(places.iter().all(|r| r.value.is_some() && r.count >= 1));

    // The registers it had when it ran are those that it works with: before it.
    let watches = status(&engine).watches;
    let row = &watches.iter().find(|w| w.id == id).unwrap().found[0];
    assert_eq!(row.instruction.as_ref().unwrap().address.0, hurt);
    let view = touch(&engine, id, row);
    assert_eq!(view.operands.len(), 1);
    assert!((cells..cells + 32).contains(&view.operands[0].address.0));

    // Kept when the debugger has left.
    ask(&engine, Request::StopWatch { id });
    assert_eq!(rows(&engine, id).len(), 8);
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn a_found_instruction_shows_its_registers_calls_and_operands() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let calm = testbed.address("calm");
    let request = Request::Watch { address: Address(calm), size: 4, access: Access::Write };
    let Reply::Watch(id) = ask(&engine, request) else {
        panic!("no watch");
    };
    let row = found(&engine, id);
    check(&touch(&engine, id, &row), &row, calm);

    // Still there when the debugger has left.
    ask(&engine, Request::StopWatch { id });
    assert_ne!(status(&engine).debugger, Some(DebuggerState::Attached));
    check(&touch(&engine, id, &row), &row, calm);

    // Not for a place that nothing wrote.
    let nowhere = Request::Touch { watch: id, next: Address(row.next.0 + 1) };
    assert!(engine.handle(nowhere).is_err());
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn a_watch_that_was_stopped_watches_again() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let watch = Request::Watch { address: Address(testbed.address("calm")), size: 4, access: Access::Write };
    let Reply::Watch(id) = ask(&engine, watch) else {
        panic!("a watch");
    };
    let row = found(&engine, id);
    // The words of the stack come with what is known of a hit.
    let view = touch(&engine, id, &row);
    assert_eq!(view.words[0].offset, 0);
    assert!(view.words.iter().any(|w| w.hint.is_some()), "{view:?}");

    // Stopped, the debugger leaves. What was found stays, under the same number.
    ask(&engine, Request::StopWatch { id });
    let stopped = status(&engine).watches;
    assert!(stopped.len() == 1 && !stopped[0].active);
    let before = stopped[0].found[0].count;

    ask(&engine, Request::ResumeWatch { id });
    let start = Instant::now();
    loop {
        let watches = status(&engine).watches;
        assert!(watches.len() == 1 && watches[0].id == id && watches[0].active);
        if watches[0].found[0].count > before {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "not counted on");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Off and on in quick succession, as a person who clicks does.
    for _ in 0..30 {
        ask(&engine, Request::StopWatch { id });
        testbed.is_well();
        ask(&engine, Request::ResumeWatch { id });
        testbed.is_well();
    }
    ask(&engine, Request::RemoveWatch { id });
    assert!(status(&engine).watches.is_empty());
    testbed.is_well();
}
