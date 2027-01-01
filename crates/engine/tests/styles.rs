//! Numbers kept big-endian and text kept as UTF-16, found and written in another process:
//! `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::{Engine, ask, attach, status};
use scry_protocol::{Address, Edit, Request, Scope, Style, Test, ValueType};
use scry_testbed::Testbed;
use std::time::{Duration, Instant};

/// Scans, waits for the end, and says whether the place at `address` is among the results.
fn finds(engine: &Engine, kind: ValueType, style: Style, text: &str, address: u64) -> bool {
    let request = Request::Scan {
        kind,
        test: Test::Exact(text.into()),
        scope: Scope::default(),
        notation: Default::default(),
        style,
        compare: Default::default(),
    };
    ask(engine, request);
    let start = Instant::now();
    while status(engine).progress.is_some() {
        assert!(start.elapsed() < Duration::from_secs(30), "still scanning");
        std::thread::sleep(Duration::from_millis(5));
    }
    let found = status(engine).scan.unwrap().count;
    let rows = ask(engine, Request::Results(scry_protocol::Rows { from: 0, count: found.min(1000) }));
    let scry_protocol::Reply::Results(rows) = rows else {
        panic!("{rows:?}");
    };
    let found = rows.iter().any(|row| row.address == Address(address));
    ask(engine, Request::NewScan);
    found
}

#[test]
#[ignore = "needs the testbed"]
fn big_endian_and_utf16_in_another_process() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let big = Style { big_endian: true, ..Style::default() };
    let at = testbed.address("big_endian");
    assert!(finds(&engine, ValueType::Int, big, "12648430", at));
    // Not as little endian: the bytes are the other way round.
    assert!(!finds(&engine, ValueType::Int, Style::default(), "12648430", at));

    let wide = Style { utf16: true, ..Style::default() };
    let at = testbed.address("wide_name");
    assert!(finds(&engine, ValueType::Text, wide, "HeroOfTime", at));
    assert!(!finds(&engine, ValueType::Text, wide, "heroOFtime", at));
    let loose = Style { ignore_case: true, ..wide };
    assert!(finds(&engine, ValueType::Text, loose, "heroOFtime", at));
    assert!(!finds(&engine, ValueType::Text, Style::default(), "HeroOfTime", at));

    // An entry from the results keeps the order, and writes that way.
    let request = Request::Scan {
        kind: ValueType::Int,
        test: Test::Exact("12648430".into()),
        scope: Scope::default(),
        notation: Default::default(),
        style: big,
        compare: Default::default(),
    };
    ask(&engine, request);
    while status(&engine).progress.is_some() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let addresses = vec![Address(testbed.address("big_endian"))];
    ask(&engine, Request::AddResults { addresses });
    let entry = status(&engine).entries[0].clone();
    assert_eq!((entry.style, entry.value.as_deref()), (big, Some("12648430")));
    let edit = Edit::Value("1".into());
    ask(&engine, Request::EditEntry { id: entry.id, edit });
    assert_eq!(status(&engine).entries[0].value.as_deref(), Some("1"));
}
