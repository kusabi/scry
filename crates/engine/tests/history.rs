//! Undo and redo of the table: a session on a real process, this test itself.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Edit, Notation, Reply, Request, Status, ValueType};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::time::Duration;

fn status(session: &Arc<Session>) -> Status {
    match session.handle(Request::Status { rows: None }) {
        Ok(Reply::Status(status)) => status,
        other => panic!("{other:?}"),
    }
}

fn attached() -> Arc<Session> {
    // Not the recent files of whoever runs the tests.
    let session = Session::start_in(None);
    let pid = std::process::id();
    session.handle(Request::Attach { pid }).unwrap();
    session
}

fn address(value: &AtomicI32) -> Address {
    Address(value.as_ptr() as u64)
}

#[test]
fn each_change_is_one_step_that_can_be_taken_back_and_made_again() {
    let session = attached();
    let values = [AtomicI32::new(1), AtomicI32::new(2)];
    assert!(session.handle(Request::UndoTable).is_err());
    let adding = Request::AddAddresses { addresses: values.iter().map(address).collect(), kind: ValueType::Int };
    session.handle(adding).unwrap();
    let ids: Vec<u64> = status(&session).entries.iter().map(|e| e.id).collect();
    let edits = Request::EditEntries {
        ids: ids.clone(),
        edits: vec![Edit::Description("gold".into()), Edit::Notation(Notation::Hex)],
    };
    session.handle(edits).unwrap();
    let grouping = Request::AddGroup { parent: None, before: None, ids: ids.clone() };
    session.handle(grouping).unwrap();
    // Neither changes the table: no steps of their own.
    let value = Edit::Value("7".into());
    session.handle(Request::EditEntry { id: ids[0], edit: value }).unwrap();
    let same = Edit::Description("gold".into());
    session.handle(Request::EditEntry { id: ids[0], edit: same }).unwrap();

    session.handle(Request::UndoTable).unwrap();
    let seen = status(&session);
    assert!(seen.groups.is_empty());
    assert_eq!(seen.order, ids);
    assert!(seen.table.can_undo && seen.table.can_redo);
    session.handle(Request::UndoTable).unwrap();
    let seen = status(&session);
    assert!((seen.entries.iter()).all(|e| e.description != "gold" && e.notation != Notation::Hex));
    session.handle(Request::UndoTable).unwrap();
    let seen = status(&session);
    assert!(seen.entries.is_empty() && !seen.table.can_undo && !seen.table.unsaved);
    // The target is left as it is.
    assert_eq!(values[0].load(SeqCst), 7);

    for _ in 0..3 {
        session.handle(Request::RedoTable).unwrap();
    }
    let seen = status(&session);
    assert_eq!(seen.groups.len(), 1);
    assert_eq!(seen.entries[1].description, "gold");
    assert!(session.handle(Request::RedoTable).is_err());

    // A new change ends what could be redone.
    session.handle(Request::UndoTable).unwrap();
    session.handle(Request::RemoveEntries { ids: vec![ids[0]] }).unwrap();
    assert!(!status(&session).table.can_redo);
    session.handle(Request::NewTable { discard: true }).unwrap();
    assert!(!status(&session).table.can_undo);
}

#[test]
fn what_is_taken_away_or_elsewhere_is_no_longer_frozen() {
    let session = attached();
    let values = [AtomicI32::new(10), AtomicI32::new(20)];
    let kind = ValueType::Int;
    let adding = Request::AddAddress { address: address(&values[0]).to_string(), kind };
    session.handle(adding).unwrap();
    let id = status(&session).entries[0].id;
    let freeze = |frozen| session.handle(Request::SetFrozen { id, frozen }).unwrap();
    freeze(true);

    // A change that leaves it where it is leaves it frozen.
    let edit = Edit::Description("gold".into());
    session.handle(Request::EditEntry { id, edit }).unwrap();
    session.handle(Request::UndoTable).unwrap();
    assert!(status(&session).entries[0].frozen);

    // Back at its old address, it does not get the bytes of the new one.
    let edit = Edit::Address(address(&values[1]).to_string());
    session.handle(Request::EditEntry { id, edit }).unwrap();
    freeze(true);
    session.handle(Request::UndoTable).unwrap();
    assert!(!status(&session).entries[0].frozen);
    values[0].store(11, SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(values[0].load(SeqCst), 11);

    // Taken away, and back again.
    freeze(true);
    session.handle(Request::UndoTable).unwrap();
    assert!(status(&session).entries.is_empty());
    session.handle(Request::RedoTable).unwrap();
    assert!(!status(&session).entries[0].frozen);
}

#[test]
fn detaching_unfreezes_and_leaves_the_value() {
    let session = attached();
    let value = AtomicI32::new(10);
    let adding = Request::AddAddress { address: address(&value).to_string(), kind: ValueType::Int };
    session.handle(adding).unwrap();
    let id = status(&session).entries[0].id;
    let freeze = Request::SetFrozen { id, frozen: true };
    session.handle(freeze).unwrap();
    value.store(11, SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(value.load(SeqCst), 10);

    let keep_patches = false;
    session.handle(Request::Detach { keep_patches }).unwrap();
    assert!(!status(&session).entries[0].frozen);
    assert_eq!(value.load(SeqCst), 10);
    value.store(11, SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(value.load(SeqCst), 11);
}
