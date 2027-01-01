//! Bits in the table, on the testbed: `just test-live`. The bits next to them never stop changing.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Edit, Notation, Reply, Request, Status, ValueType};
use scry_testbed::Testbed;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn status(session: &Arc<Session>) -> Status {
    match session.handle(Request::Status { rows: None }).unwrap() {
        Reply::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

fn flags(testbed: &mut Testbed) -> u32 {
    testbed.value("flags").parse().unwrap()
}

/// The count in bits 16 to 31 only goes up, and wraps. A neighbour that was written back as it
/// was read would take it back.
fn counts_on(before: u32, now: u32) -> bool {
    ((now >> 16).wrapping_sub(before >> 16) & 0xFFFF) < 0x8000
}

#[test]
#[ignore = "needs the testbed"]
fn bits_are_set_and_frozen_while_their_neighbours_change() {
    let mut testbed = Testbed::start();
    let session = Session::start_in(None);
    session.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    let address = format!("0x{}", Address(testbed.address("flags")));
    let mut ids = Vec::new();
    // Six bits across two bytes, and one bit by itself.
    for (start, length) in [(4, 6), (1, 1)] {
        let kind = ValueType::bits(start, length).unwrap();
        let address = address.clone();
        session.handle(Request::AddAddress { address, kind }).unwrap();
        ids.push(status(&session).entries.last().unwrap().id);
    }
    let (wide, single) = (ids[0], ids[1]);
    let value_of = |id: u64| {
        let rows = status(&session).entries;
        rows.iter().find(|e| e.id == id).unwrap().value.clone()
    };
    let set = |id: u64, text: &str| {
        let edit = Edit::Value(text.into());
        session.handle(Request::EditEntry { id, edit }).unwrap();
    };
    let wide_bits = |testbed: &mut Testbed| (flags(testbed) >> 4) & 0x3F;
    let single_bit = |testbed: &mut Testbed| (flags(testbed) >> 1) & 1;

    // The neighbours do change while we look.
    let mut seen = std::collections::HashSet::new();
    let start = Instant::now();
    while seen.len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(5), "the neighbours stand still");
        seen.insert(flags(&mut testbed) & 0xFC0C);
        std::thread::sleep(Duration::from_millis(1));
    }

    // Many writes: only its bits are ours, and what the target counts is never taken back.
    let mut before = flags(&mut testbed);
    for round in 0..150u32 {
        let wanted = [0, 63, 37, 10][round as usize % 4];
        set(wide, &wanted.to_string());
        set(single, &(round % 2).to_string());
        let now = flags(&mut testbed);
        assert_eq!((now >> 4) & 0x3F, wanted, "round {round}");
        assert_eq!((now >> 1) & 1, round % 2, "round {round}");
        assert!(counts_on(before, now), "round {round}: {before:X} then {now:X}");
        before = now;
    }
    set(wide, "10");
    assert_eq!(value_of(wide).as_deref(), Some("10"));

    // Shown as ones and zeros.
    let edit = Edit::Notation(Notation::Binary);
    session.handle(Request::EditEntry { id: wide, edit }).unwrap();
    assert_eq!(value_of(wide).as_deref(), Some("001010"));

    // Frozen, the testbed flips its bits and they are put back, and the others are left alone.
    set(wide, "10101");
    session.handle(Request::SetFrozen { id: wide, frozen: true }).unwrap();
    set(single, "0");
    testbed.tell("flip_flags");
    let start = Instant::now();
    while wide_bits(&mut testbed) != 21 {
        assert!(start.elapsed() < Duration::from_secs(5), "not put back");
    }
    // Not frozen: it stays as the testbed made it.
    assert_eq!(single_bit(&mut testbed), 1);
    let mut before = flags(&mut testbed);
    let mut seen = std::collections::HashSet::new();
    for round in 0..200 {
        std::thread::sleep(Duration::from_millis(2));
        let now = flags(&mut testbed);
        assert_eq!((now >> 4) & 0x3F, 21, "round {round}");
        assert!(counts_on(before, now), "round {round}: {before:X} then {now:X}");
        seen.insert(now & 0xFC0C);
        before = now;
    }
    assert!(seen.len() > 1, "the neighbours were held still");

    testbed.is_well();
}
