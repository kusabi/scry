//! Real engine processes, each with a pipe of its own.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_protocol::{Client, PROTOCOL, Reply, Request, Scope, Status, Test, ValueType, pipe_name};
use std::path::Path;
use std::time::{Duration, Instant};

const ENGINE: &str = env!("CARGO_BIN_EXE_scry-engine");

/// The engine takes the name of its pipe from the environment, so all tests here share one.
fn pipe() -> String {
    static NAME: std::sync::Once = std::sync::Once::new();
    // SAFETY: before any test thread reads or starts anything.
    NAME.call_once(|| unsafe {
        std::env::set_var("SCRY_PIPE", format!("scry-test-{}", std::process::id()));
    });
    pipe_name()
}

fn connect() -> Client {
    Client::connect_with(&pipe(), Path::new(ENGINE)).unwrap()
}

fn status(client: &mut Client) -> Status {
    match client.request(Request::Status { rows: None }).unwrap() {
        Ok(Reply::Status(status)) => status,
        other => panic!("{other:?}"),
    }
}

fn ends(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
}

// One test: its steps are about one engine.
#[test]
fn a_session_outlives_its_clients() {
    let mut first = connect();
    assert_eq!(first.hello.protocol, PROTOCOL);
    assert_ne!(first.hello.pid, std::process::id());
    assert!(!first.is_outdated());
    let engine = first.hello.pid;

    let pid = std::process::id();
    first.request(Request::Attach { pid }).unwrap().unwrap();
    let gold = Box::new(913_377_551_i32);
    let scan = Request::Scan {
        kind: ValueType::Int,
        test: Test::Exact(gold.to_string()),
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    };
    first.request(scan).unwrap().unwrap();
    // It goes on without the client that asked for it.
    drop(first);

    let mut second = connect();
    assert_eq!(second.hello.pid, engine);
    let start = Instant::now();
    while status(&mut second).progress.is_some() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    let after = status(&mut second);
    assert_eq!(after.process.unwrap().pid, pid);
    assert!(after.scan.unwrap().count >= 1);

    // Bytes come as bytes, and the connection goes on after them.
    let address = scry_protocol::Address(&raw const *gold as u64);
    let bytes = second.read_memory(address, 4).unwrap().unwrap();
    assert_eq!(bytes[..4], gold.to_le_bytes());
    assert_eq!(bytes[4..], [1; 4]);

    // A refusal is an answer: the connection goes on.
    assert!(second.request(Request::UndoScan).unwrap().is_err());

    // Leaving ends the engine only when nobody else is there.
    let third = connect();
    third.leave();
    assert_eq!(status(&mut second).process.unwrap().pid, pid);
    std::thread::sleep(Duration::from_millis(200));
    second.leave();
    ends(|| std::fs::File::options().read(true).open(pipe()).is_err());

    let mut fresh = connect();
    assert_ne!(fresh.hello.pid, engine);
    assert!(status(&mut fresh).process.is_none());
    fresh.stop();
}
