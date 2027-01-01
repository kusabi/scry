//! Changing code on the testbed, and taking it back: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Access, Address, CodeLine, Edit, Reply, Request, Status, ValueType};
use scry_testbed::Testbed;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Engine = Arc<Session>;

fn attach(testbed: &Testbed) -> Engine {
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    engine
}

fn status(engine: &Engine) -> Status {
    match engine.handle(Request::Status { rows: None }).unwrap() {
        Reply::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

/// The instruction that writes `calm`, as found by watching it.
fn writer(engine: &Engine, address: Address) -> CodeLine {
    engine.handle(Request::Watch { address, size: 4, access: Access::Write }).unwrap();
    let start = Instant::now();
    loop {
        let watch = status(engine).watches.remove(0);
        if let Some(found) = watch.found.into_iter().find_map(|f| f.instruction) {
            engine.handle(Request::RemoveWatch { id: watch.id }).unwrap();
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no write");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn stands_still(testbed: &mut Testbed) -> bool {
    // It is written every 2 ms.
    let before = testbed.value("calm");
    std::thread::sleep(Duration::from_millis(100));
    testbed.value("calm") == before
}

fn patch(engine: &Engine, line: &CodeLine) -> Result<Reply, String> {
    engine.handle(Request::Patch {
        address: line.address,
        expected: line.bytes.clone(),
        bytes: "90".repeat(line.bytes.len() / 2),
    })
}

#[test]
#[ignore = "needs the testbed"]
fn an_instruction_is_replaced_and_restored() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let line = writer(&engine, Address(testbed.address("calm")));

    patch(&engine, &line).unwrap();
    assert!(stands_still(&mut testbed));
    let patches = status(&engine).patches;
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].original, line.bytes);
    assert_eq!(patches[0].before, line.text);
    // It is not what it was: nothing is written over it.
    assert!(patch(&engine, &line).is_err());

    let id = patches[0].id;
    engine.handle(Request::Restore { id }).unwrap();
    assert!(!stands_still(&mut testbed));
    assert!(status(&engine).patches.is_empty());

    // Detaching takes it back.
    patch(&engine, &line).unwrap();
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    assert!(!stands_still(&mut testbed));
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn a_patch_stays_when_the_user_keeps_it() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let line = writer(&engine, Address(testbed.address("calm")));
    patch(&engine, &line).unwrap();
    engine.handle(Request::Detach { keep_patches: true }).unwrap();
    assert!(status(&engine).process.is_none());
    assert!(stands_still(&mut testbed));

    // It is code like any other from now on: not listed, and not taken back.
    let pid = testbed.pid();
    engine.handle(Request::Attach { pid }).unwrap();
    assert!(status(&engine).patches.is_empty());
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    // That it still answers is all there is to check: `is_well` wants this to move.
    assert!(stands_still(&mut testbed));
}

#[test]
#[ignore = "needs the testbed"]
fn a_typed_instruction_shows_before_it_is_written() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let spin = Address(testbed.address("spin"));
    let assemble = |text: &str| {
        let request = Request::Assemble { address: spin, text: text.into() };
        match engine.handle(request) {
            Ok(Reply::Assemble(replacement)) => Ok(replacement),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e),
        }
    };
    let short = assemble("nop").unwrap();
    assert_eq!((short.bytes.as_str(), short.nops), ("90", 0));
    assert!(short.overwritten.is_empty());
    let long = assemble("mov eax, 1").unwrap();
    assert_eq!(long.bytes, "B801000000");
    assert_eq!(long.expected, "9090909090");
    assert_eq!(long.overwritten.len(), 4);
    assert!(assemble("mov eax, nothing").is_err());

    // A shorter one is filled up.
    let line = writer(&engine, Address(testbed.address("calm")));
    let request = Request::Assemble { address: line.address, text: "ret".into() };
    match engine.handle(request) {
        Ok(Reply::Assemble(r)) => assert_eq!(r.nops, line.bytes.len() / 2 - 1),
        other => panic!("{other:?}"),
    }
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn code_that_a_thread_stands_in_is_left_alone() {
    let mut testbed = Testbed::start();
    testbed.tell("spin");
    let engine = attach(&testbed);
    let spin = Address(testbed.address("spin"));
    // The thread is at the jump, after the eight nops.
    let over_it = Request::Patch { address: spin, expected: "9090909090909090EBFE".into(), bytes: "CC".repeat(10) };
    let refused = engine.handle(over_it).unwrap_err();
    assert!(refused.contains("thread"), "{refused}");
    // Up to it is fine.
    engine.handle(Request::Patch { address: spin, expected: "90".repeat(8), bytes: "66".repeat(7) + "90" }).unwrap();
    // Also by typing bytes on the Memory page: in code, that is a patch too.
    engine.handle(Request::Write { address: spin, kind: None, value: "90".into(), length: None }).unwrap();
    assert_eq!(status(&engine).patches.len(), 2);
    // The first is covered by the second.
    let id = status(&engine).patches[0].id;
    let covered = engine.handle(Request::Restore { id }).unwrap_err();
    assert!(covered.contains("later"), "{covered}");
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    let look = attach(&testbed).read_memory(spin, 10).unwrap();
    assert_eq!(look[..10], [0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0xeb, 0xfe]);
    testbed.is_well();
}

/// An entry of the table is another way to write: into code that is a patch, too.
#[test]
#[ignore = "needs the testbed"]
fn a_table_entry_in_code_is_patched() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let spin = Address(testbed.address("spin"));
    let original = [0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0xeb, 0xfe];
    engine.handle(Request::AddAddress { address: spin.to_string(), kind: ValueType::Bytes }).unwrap();
    let id = status(&engine).entries[0].id;

    let edit = Edit::Value("?? 66 ?? 90".into());
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    let patches = status(&engine).patches;
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].address, Address(spin.0 + 1));
    assert_eq!(patches[0].original, "90");
    assert_eq!(patches[0].bytes, "66");

    // A number, too.
    let edit = Edit::Kind(ValueType::Byte);
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    let edit = Edit::Value("102".into());
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    assert_eq!(status(&engine).patches.len(), 2);

    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    assert_eq!(engine.read_memory(spin, 10).unwrap()[..10], original);
}
