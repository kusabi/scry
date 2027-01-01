//! Functions and their names, on the testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, CodeLine, Edit, Reply, Request, Status, ValueType};
use scry_testbed::Testbed;
use std::sync::Arc;

type Engine = Arc<Session>;

fn attach(testbed: &Testbed) -> Engine {
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    engine
}

fn resolve(engine: &Engine, text: &str) -> Result<Address, String> {
    match engine.handle(Request::Resolve { address: text.into() })? {
        Reply::Resolve(address) => Ok(address),
        other => panic!("{other:?}"),
    }
}

fn listing(engine: &Engine, address: Address, before: usize, count: usize) -> Vec<CodeLine> {
    let request = Request::Disassemble { address, before, count };
    match engine.handle(request).unwrap() {
        Reply::Disassemble(lines) => lines,
        other => panic!("{other:?}"),
    }
}

fn entry_id(engine: &Engine) -> u64 {
    match engine.handle(Request::Status { rows: None }) {
        Ok(Reply::Status(status)) => status.entries[0].id,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs the testbed"]
fn names_can_be_typed_and_are_shown() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);

    // From the exports of a module of Windows, however the module is written.
    let sleep = resolve(&engine, "kernel32.Sleep").unwrap();
    assert_eq!(resolve(&engine, "KERNEL32.DLL.Sleep"), Ok(sleep));
    assert_eq!(resolve(&engine, "kernel32.Sleep+1A"), Ok(Address(sleep.0 + 0x1a)));
    assert!(resolve(&engine, "kernel32.NoSuchThing").is_err());
    assert_eq!(resolve(&engine, "7FF0"), Ok(Address(0x7ff0)));

    // From the PDB of the testbed.
    let show = Address(testbed.address("show"));
    assert_eq!(resolve(&engine, "scry-testbed.scry_testbed::show"), Ok(show));

    let line = listing(&engine, sleep, 0, 1).remove(0);
    let function = line.function.unwrap();
    assert_eq!(function.start, sleep);
    let name = function.name.unwrap().to_ascii_lowercase();
    assert_eq!(name, "kernel32.sleep");
    let place = function.place.unwrap();
    assert!(place.to_ascii_lowercase().starts_with("kernel32.dll+"), "{place}");
    assert_eq!(resolve(&engine, &place), Ok(sleep));

    // A name where an address is kept.
    let text = "kernel32.Sleep".into();
    let kind = ValueType::Int;
    engine.handle(Request::AddAddress { address: text, kind }).unwrap();
    let id = entry_id(&engine);
    let edit = Edit::Address("kernel32.Sleep+4".into());
    engine.handle(Request::EditEntry { id, edit }).unwrap();
    let Ok(Reply::Status(Status { entries, .. })) = engine.handle(Request::Status { rows: None }) else {
        panic!("no status");
    };
    assert_eq!(entries[0].address, Some(Address(sleep.0 + 4)));
}

#[test]
#[ignore = "needs the testbed"]
fn functions_start_where_the_unwind_tables_say() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let show = resolve(&engine, "scry-testbed.scry_testbed::show").unwrap();

    // From the middle of it, looking back.
    let inside = listing(&engine, show, 0, 6).remove(5).address;
    let lines = listing(&engine, inside, 20, 40);
    let start = lines.iter().find(|l| l.address == show);
    let function = start.and_then(|l| l.function.clone()).unwrap();
    assert_eq!((function.start, function.guessed), (show, false));
    assert_eq!(function.name.as_deref(), Some("scry-testbed.scry_testbed::show"));
    let here = lines.iter().find(|l| l.address == inside).unwrap();
    assert_eq!(here.function.as_ref().map(|f| f.start), Some(show));

    // It calls others, which have names.
    let lines = listing(&engine, show, 0, 200);
    let named = lines.iter().filter_map(|l| l.target.as_ref()?.name.as_ref());
    assert!(named.count() > 0);
}

#[test]
#[ignore = "needs the testbed"]
fn modules_are_listed_with_the_program_first() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let Reply::Modules(modules) = engine.handle(Request::Modules).unwrap() else {
        panic!("no modules");
    };
    assert_eq!(modules[0].name, "scry-testbed.exe");
    let show = testbed.address("show");
    let base = modules[0].base.0;
    assert!(show >= base && show < base + modules[0].size);
    assert!(!listing(&engine, modules[0].code, 0, 20).is_empty(), "its code can be shown");
}
