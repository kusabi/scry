//! Entries that follow a chain of pointers the testbed moves: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Edit, EntryRow, Reply, Request, ValueType};
use scry_testbed::Testbed;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Engine = Arc<Session>;

fn entry(engine: &Engine) -> EntryRow {
    match engine.handle(Request::Status { rows: None }) {
        Ok(Reply::Status(status)) => status.entries[0].clone(),
        other => panic!("{other:?}"),
    }
}

/// Waits for a frozen value to be written again.
fn becomes(testbed: &mut Testbed, name: &str, value: &str) {
    let start = Instant::now();
    while testbed.value(name) != value {
        assert!(start.elapsed() < Duration::from_secs(5), "{name} stays");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write(engine: &Engine, address: u64, value: &str) {
    engine
        .handle(Request::Write {
            address: Address(address),
            kind: Some(ValueType::Int),
            value: value.into(),
            length: None,
        })
        .unwrap();
}

#[test]
#[ignore = "needs the testbed"]
fn a_value_behind_pointers_is_found_again_after_it_moves() {
    let mut testbed = Testbed::start();
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    let root = testbed.address("chain_root");
    let add = |text: String| {
        let (address, kind) = (text, ValueType::Int);
        engine.handle(Request::AddAddress { address, kind })
    };
    // A path that is not one is refused, and adds nothing.
    assert!(add(format!("[[{root:X}]+10")).is_err());
    add(format!("[[{root:X}]+10]+8")).unwrap();

    let before = testbed.address("chain");
    let row = entry(&engine);
    assert_eq!(row.value.as_deref(), Some("4242"));
    assert_eq!(row.address, Some(Address(before)));
    assert_eq!((row.offsets.clone(), row.steps.len()), (vec!["10".into(), "8".into()], 3));
    assert_eq!(row.steps[0], Address(root));
    // Kept by its module, as any place.
    assert!(row.place.starts_with("[[") && row.place.ends_with("]+10]+8"), "{}", row.place);
    assert!(!row.base.is_empty() && row.base != row.place);

    // Looked at again: the value is somewhere else now, and the entry has it.
    testbed.tell("move");
    let after = testbed.address("chain");
    assert_ne!(before, after);
    let row = entry(&engine);
    assert_eq!((row.value.as_deref(), row.address), (Some("4242"), Some(Address(after))));

    // Written again at every write of a frozen value.
    let id = row.id;
    let edit = Edit::Value("7".into());
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    assert_eq!(testbed.value("chain"), "7");
    engine.handle(Request::SetFrozen { id, frozen: true }).unwrap();
    testbed.tell("move");
    let moved = testbed.address("chain");
    assert_ne!(after, moved);
    write(&engine, moved, "1");
    becomes(&mut testbed, "chain", "7");
    // Not where the value was.
    write(&engine, after, "3");
    std::thread::sleep(Duration::from_millis(400));
    let old = engine.read_memory(Address(after), 4).unwrap();
    assert_eq!(old[..4], 3i32.to_le_bytes());

    // A broken path shows no value and writes nothing.
    testbed.tell("unlink");
    let row = entry(&engine);
    assert_eq!((row.value, row.address, row.steps.len()), (None, None, 1));
    write(&engine, moved, "1");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(testbed.value("chain"), "1");
    let edit = Edit::Value("5".into());
    let error = engine.handle(Request::EditEntry { id, edit }).unwrap_err();
    assert!(error.contains("cannot read a pointer"), "{error}");
    assert_eq!(testbed.value("chain"), "1");

    // And it is followed again once the chain leads somewhere.
    testbed.tell("move");
    becomes(&mut testbed, "chain", "7");

    // Offsets are edited one by one, and a whole path splits into them.
    let edit = Edit::Offsets(vec!["10".into(), "0".into()]);
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    let row = entry(&engine);
    assert_eq!(row.address, Some(Address(testbed.address("chain") - 8)));
    assert!(!row.frozen, "its bytes were of another place");
    let edit = Edit::Address(format!("[[{root:X}]+10]+8"));
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    assert_eq!(entry(&engine).offsets, ["10", "8"]);
    let edit = Edit::Address(format!("{root:X}"));
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    let row = entry(&engine);
    assert_eq!((row.offsets.len(), row.address), (0, Some(Address(root))));
}
