//! What Scry is for, from start to end, on the testbed: `just test-live`.
//!
//! Through the pipe, as every client does it.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_protocol::{
    Access, Address, Client, DebuggerState, Edit, Reply, Request, Rows, Scope, Status, Test, ValueType, pipe_name,
};
use scry_testbed::Testbed;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Engine(Option<Client>);

impl Engine {
    /// One of its own for this test: `name` tells it from those of other tests.
    fn start(name: &str) -> Self {
        // An engine takes the name of its pipe from the environment, which all tests share.
        static STARTING: Mutex<()> = Mutex::new(());
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: Windows guards the environment with a lock of its own.
        unsafe {
            std::env::set_var("SCRY_PIPE", format!("scry-{name}-{}", std::process::id()));
            // Not the recent files of whoever runs the tests.
            let data = std::env::temp_dir().join(format!("scry-{name}-{}", std::process::id()));
            std::env::set_var("SCRY_DATA", data);
        }
        let program = Path::new(env!("CARGO_BIN_EXE_scry-engine"));
        Engine(Some(Client::connect_with(&pipe_name(), program).unwrap()))
    }

    fn try_ask(&mut self, request: Request) -> Result<Reply, String> {
        self.0.as_mut().unwrap().request(request).unwrap()
    }

    fn ask(&mut self, request: Request) -> Reply {
        self.try_ask(request).unwrap()
    }

    fn status(&mut self) -> Status {
        let rows = Some(Rows { from: 0, count: 10 });
        match self.ask(Request::Status { rows }) {
            Reply::Status(status) => status,
            other => panic!("{other:?}"),
        }
    }

    fn until(&mut self, what: &str, so: impl Fn(&Status) -> bool) -> Status {
        let start = Instant::now();
        loop {
            let status = self.status();
            if so(&status) {
                return status;
            }
            let waited = start.elapsed();
            assert!(waited < Duration::from_secs(10), "{what}: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn scan(&mut self, test: Test) -> Status {
        self.ask(Request::Scan {
            kind: ValueType::Int,
            test,
            scope: Scope::default(),
            notation: Default::default(),
            style: Default::default(),
            compare: Default::default(),
        });
        let status = self.until("scan", |s| s.progress.is_none());
        assert_eq!(status.scan_error, None);
        status
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(client) = self.0.take() {
            client.stop();
        }
    }
}

#[test]
#[ignore = "needs the testbed"]
fn from_a_value_to_the_code_that_writes_it() {
    let mut testbed = Testbed::start();
    let gold = Address(testbed.address("gold"));
    let mut engine = Engine::start("milestone");

    // Attach.
    engine.ask(Request::Attach { pid: testbed.pid() });

    // Scan for a known value, and narrow it down.
    let value = testbed.value("gold");
    engine.scan(Test::Exact(value));
    testbed.tell("");
    let mut status = engine.scan(Test::IncreasedBy("5".into()));
    // As in any program, copies of the value lie around, on the stack where it was printed.
    while status.scan.as_ref().unwrap().count > 10 {
        testbed.tell("");
        status = engine.scan(Test::IncreasedBy("5".into()));
    }
    let row = status.rows.iter().find(|r| r.address == gold).unwrap();
    assert_eq!(row.value, Some(testbed.value("gold")));

    // Find which instruction writes to it.
    engine.ask(Request::Watch { address: gold, size: 4, access: Access::Write });
    assert_eq!(engine.status().debugger, Some(DebuggerState::Attached));
    testbed.tell("");
    let found = |s: &Status| !s.watches[0].found.is_empty();
    let watch = engine.until("a write", found).watches.remove(0);
    assert_eq!((watch.found.len(), watch.found[0].count), (1, 1));
    let writes = watch.found[0].instruction.clone().unwrap();
    assert!(writes.text.contains('['), "{}", writes.text);

    // Show the code around it.
    let lines = match engine.ask(Request::Disassemble { address: writes.address, before: 5, count: 20 }) {
        Reply::Disassemble(lines) => lines,
        other => panic!("{other:?}"),
    };
    assert_eq!(lines.len(), 20);
    let same = |l: &&scry_protocol::CodeLine| l.address == writes.address;
    assert_eq!(lines.iter().find(same).unwrap().text, writes.text);

    // Detach. The target goes on as if nothing had been.
    engine.ask(Request::Detach { keep_patches: false });
    engine.until("the debugger leaves", |s| s.debugger.is_none());
    testbed.is_well();
    testbed.tell("");
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn edits_and_freezes() {
    let mut testbed = Testbed::start();
    let mut engine = Engine::start("table");
    engine.ask(Request::Attach { pid: testbed.pid() });
    engine
        .ask(Request::AddAddress { address: format!("0x{}", Address(testbed.address("gold"))), kind: ValueType::Int });
    let id = engine.status().entries[0].id;
    let edit = Edit::Value("42".into());
    engine.ask(Request::EditEntry { id, edit });
    assert_eq!(testbed.value("gold"), "42");
    engine.ask(Request::SetFrozen { id, frozen: true });
    testbed.tell("");
    let start = Instant::now();
    while testbed.value("gold") != "42" {
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}

#[test]
#[ignore = "needs the testbed"]
fn finds_a_byte_pattern_and_edits_it() {
    let mut testbed = Testbed::start();
    let place = Address(testbed.address("pattern"));
    let mut engine = Engine::start("pattern");
    engine.ask(Request::Attach { pid: testbed.pid() });
    // Not writable and across two chunks, with a scope that says writable only.
    engine.ask(Request::Scan {
        kind: ValueType::Bytes,
        test: Test::Exact("5C 12 ?? 77 D3 ?? AB 41".into()),
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    });
    let status = engine.until("scan", |s| s.progress.is_none());
    assert_eq!(status.scan_error, None);
    let row = status.rows.iter().find(|r| r.address == place).unwrap();
    assert_eq!(row.value.as_deref(), Some("5C 12 9E 77 D3 08 AB 41"));

    let addresses = vec![place];
    engine.ask(Request::AddResults { addresses });
    let id = engine.status().entries[0].id;
    let edit = Edit::Value("90 ?? 90".into());
    engine.ask(Request::EditEntry { id, edit });
    let edit = Edit::Length(4);
    engine.ask(Request::EditEntry { id, edit });
    let entry = engine.status().entries.remove(0);
    assert_eq!(entry.value.as_deref(), Some("90 12 90 77"));
    testbed.is_well();
}

/// A place in a module is kept as such, and found again in the next run of the program.
#[test]
#[ignore = "needs the testbed"]
fn places_in_modules() {
    let testbed = Testbed::start();
    let gold = Address(testbed.address("gold"));
    let mut engine = Engine::start("modules");
    engine.ask(Request::Attach { pid: testbed.pid() });

    engine.ask(Request::AddAddress { address: format!("{gold}"), kind: ValueType::Int });
    let entry = engine.status().entries.remove(0);
    assert!(entry.place.starts_with("scry-testbed.exe+"), "{}", entry.place);
    assert_eq!(entry.address, Some(gold));
    let Reply::Resolve(found) = engine.ask(Request::Resolve { address: entry.place.to_uppercase() }) else {
        panic!("not resolved");
    };
    assert_eq!(found, gold);

    let results = engine.scan(Test::Exact("31337".into()));
    let row = results.rows.iter().find(|r| r.address == gold);
    assert_eq!(row.and_then(|r| r.location.clone()), Some(entry.place.clone()));

    // A module that is not there gives no value, not an error.
    engine.ask(Request::AddAddress { address: "no-such.dll+10".into(), kind: ValueType::Int });
    let gone = engine.status().entries.remove(1);
    assert_eq!((gone.place.as_str(), gone.address, gone.value), ("no-such.dll+10", None, None));
    let id = gone.id;
    let frozen = engine.try_ask(Request::SetFrozen { id, frozen: true });
    assert!(frozen.is_err());
    let address = "no-such.dll+10".into();
    assert!(engine.try_ask(Request::Resolve { address }).is_err());
}

/// The table outlasts the program: what is kept by its module works again in the next run.
#[test]
#[ignore = "needs the testbed"]
fn the_table_stays_when_the_program_restarts() {
    let mut testbed = Testbed::start();
    let mut engine = Engine::start("restart");
    engine.ask(Request::Attach { pid: testbed.pid() });
    for address in [format!("{}", Address(testbed.address("gold"))), "10".into()] {
        let kind = ValueType::Int;
        engine.ask(Request::AddAddress { address, kind });
    }
    let status = engine.status();
    let id = status.entries[0].id;
    engine.ask(Request::SetFrozen { id, frozen: true });
    // Two folders deep: tables are also looked for beside the folder of a recent one.
    let folder = std::env::temp_dir().join(format!("scry-restart-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("tables")).unwrap();
    let file = folder.join("tables").join("restart.CT");
    let file = file.display().to_string();
    engine.ask(Request::SaveTable { path: Some(file.clone()), overwrite: true });

    // It ends: the entries stay, without values and nothing frozen.
    testbed.end();
    let ended = engine.until("the freeze ends", |s| s.entries.iter().all(|e| !e.frozen));
    assert_eq!(ended.entries.len(), 2);
    assert_eq!(ended.entries[0].value, None);
    engine.ask(Request::Detach { keep_patches: false });
    let detached = engine.status();
    assert_eq!(detached.entries.len(), 2);
    assert!(detached.entries.iter().all(|e| e.value.is_none() && !e.frozen));

    let mut testbed = Testbed::start();
    engine.ask(Request::Attach { pid: testbed.pid() });
    let again = engine.status();
    assert_eq!(again.entries[0].value, Some(testbed.value("gold")));
    assert!(!again.entries[0].frozen);
    // The file of this very table is not offered, only once another table is there.
    assert!(again.table.offers.is_empty());
    engine.ask(Request::NewTable { discard: false });
    assert_eq!(engine.status().table.offers, std::slice::from_ref(&file));

    // Opening one never attaches.
    engine.ask(Request::Detach { keep_patches: false });
    assert!(engine.status().table.offers.is_empty());
    engine.ask(Request::OpenTable { path: file.clone(), discard: false });
    assert!(engine.status().process.is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Another watch right after the last one went needs the debugger to be gone.
#[test]
#[ignore = "needs the testbed"]
fn watches_come_and_go() {
    let mut testbed = Testbed::start();
    let mut engine = Engine::start("watches");
    let address = Address(testbed.address("busy"));
    let watch = Request::Watch { address, size: 4, access: Access::Write };
    assert!(engine.try_ask(watch.clone()).is_err());
    for _ in 0..10 {
        engine.ask(Request::Attach { pid: testbed.pid() });
        for _ in 0..2 {
            let Reply::Watch(id) = engine.ask(watch.clone()) else {
                panic!("no watch");
            };
            engine.until("a hit", |s| !s.watches[0].found.is_empty());
            engine.ask(Request::RemoveWatch { id });
            assert!(engine.status().watches.is_empty());
        }
    }
    // One that was stopped keeps what it found.
    let mut ids = Vec::new();
    for _ in 0..2 {
        let Reply::Watch(id) = engine.ask(watch.clone()) else {
            panic!("no watch");
        };
        let found = |s: &Status| s.watches.iter().any(|w| w.id == id && !w.found.is_empty());
        engine.until("a hit", found);
        engine.ask(Request::StopWatch { id });
        ids.push(id);
    }
    let watches = engine.status().watches;
    assert_eq!(watches.iter().map(|w| w.id).collect::<Vec<_>>(), ids[1..]);
    assert!(watches.iter().all(|w| !w.active && !w.found.is_empty()));

    // The engine may end only after the debugger has left.
    engine.ask(watch);
    drop(engine);
    testbed.is_well();
}
