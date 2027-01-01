//! Groups of the table, and copying entries as text: a session on a real process, this test itself.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Edit, GroupEdit, GroupState, Reply, Request, Status, ValueType};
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

#[test]
fn a_group_turns_on_and_takes_values_for_its_entries() {
    let session = attached();
    let values = [AtomicI32::new(1), AtomicI32::new(2)];
    for value in &values {
        let address = Address(value.as_ptr() as u64).to_string();
        let kind = ValueType::Int;
        session.handle(Request::AddAddress { address, kind }).unwrap();
    }
    let reply = session.handle(Request::AddGroup { parent: None, before: None, ids: Vec::new() });
    let Ok(Reply::AddGroup(group)) = reply else {
        panic!("{reply:?}");
    };
    let ids: Vec<u64> = status(&session).entries.iter().map(|e| e.id).collect();
    let moving = Request::MoveEntries { ids: ids.clone(), parent: Some(group), before: None };
    session.handle(moving).unwrap();
    // Neither is on unless it is asked for.
    let seen = status(&session);
    assert!(!seen.groups[0].toggles_entries && !seen.groups[0].passes_values);
    for edit in [GroupEdit::TogglesEntries(true), GroupEdit::PassesValues(true)] {
        session.handle(Request::EditGroup { id: group, edit }).unwrap();
    }
    let seen = status(&session);
    assert_eq!(seen.order, vec![group, ids[0], ids[1]]);
    assert_eq!(seen.entries[0].parent, Some(group));
    assert_eq!((seen.groups[0].count, seen.groups[0].state), (2, GroupState::Off));

    // One of them on: the group shows that some are.
    let one = Request::SetFrozen { id: ids[0], frozen: true };
    session.handle(one).unwrap();
    assert_eq!(status(&session).groups[0].state, GroupState::Some);

    // The group on turns all on, and off all off.
    let all = |frozen| Request::SetFrozen { id: group, frozen };
    session.handle(all(true)).unwrap();
    let seen = status(&session);
    assert_eq!(seen.groups[0].state, GroupState::On);
    assert!(seen.entries.iter().all(|e| e.frozen));
    session.handle(all(false)).unwrap();
    assert!(status(&session).entries.iter().all(|e| !e.frozen));

    // A value typed for the group goes to all, unless it is set not to.
    let value = |text: &str| Request::SetValues { ids: vec![group], value: text.into() };
    session.handle(value("9")).unwrap();
    assert_eq!([values[0].load(SeqCst), values[1].load(SeqCst)], [9, 9]);
    let edit = GroupEdit::PassesValues(false);
    let request = Request::EditGroup { id: group, edit };
    session.handle(request).unwrap();
    let Ok(Reply::SetValues(failures)) = session.handle(value("5")) else {
        panic!("no reply");
    };
    assert_eq!(failures.len(), 1);
    assert_eq!(values[0].load(SeqCst), 9);

    // Switched off, turning it on does nothing to the entries, and it shows its own state.
    let edit = GroupEdit::TogglesEntries(false);
    let request = Request::EditGroup { id: group, edit };
    session.handle(request).unwrap();
    session.handle(all(true)).unwrap();
    let seen = status(&session);
    assert_eq!(seen.groups[0].state, GroupState::On);
    assert!(seen.entries.iter().all(|e| !e.frozen));

    // Removing the group removes what is in it, and stops what was frozen.
    let one = Request::SetFrozen { id: ids[0], frozen: true };
    session.handle(one).unwrap();
    let remove = Request::RemoveEntries { ids: vec![group] };
    session.handle(remove).unwrap();
    let seen = status(&session);
    assert!(seen.entries.is_empty() && seen.groups.is_empty() && seen.order.is_empty());
    values[0].store(0, SeqCst);
    std::thread::sleep(Duration::from_millis(350));
    assert_eq!(values[0].load(SeqCst), 0);
}

#[test]
fn an_entry_holds_others_and_freezes_by_itself() {
    let session = attached();
    let value = AtomicI32::new(1);
    for _ in 0..2 {
        let address = Address(value.as_ptr() as u64).to_string();
        let kind = ValueType::Int;
        session.handle(Request::AddAddress { address, kind }).unwrap();
    }
    let ids: Vec<u64> = status(&session).entries.iter().map(|e| e.id).collect();
    let moving = Request::MoveEntries { ids: vec![ids[1]], parent: Some(ids[0]), before: None };
    session.handle(moving).unwrap();
    let edit = Edit::HideWhenOff(true);
    let request = Request::EditEntry { id: ids[0], edit };
    session.handle(request).unwrap();
    let freeze = Request::SetFrozen { id: ids[0], frozen: true };
    session.handle(freeze).unwrap();
    let seen = status(&session);
    assert_eq!(seen.entries[1].parent, Some(ids[0]));
    assert_eq!((seen.entries[0].count, seen.entries[0].hide_when_off), (1, true));
    assert!(seen.entries[0].frozen && !seen.entries[1].frozen);
}

#[test]
fn a_group_that_hides_its_entries_stays_on_if_none_can_be_frozen() {
    let session = attached();
    let kind = ValueType::Int;
    let address = "1000".into();
    session.handle(Request::AddAddress { address, kind }).unwrap();
    let reply = session.handle(Request::AddGroup { parent: None, before: None, ids: Vec::new() });
    let Ok(Reply::AddGroup(group)) = reply else {
        panic!("{reply:?}");
    };
    let moving = Request::MoveEntries { ids: vec![status(&session).entries[0].id], parent: Some(group), before: None };
    session.handle(moving).unwrap();
    let edit = GroupEdit::TogglesEntries(true);
    session.handle(Request::EditGroup { id: group, edit }).unwrap();
    let edit = GroupEdit::HideWhenOff(true);
    let request = Request::EditGroup { id: group, edit };
    session.handle(request).unwrap();
    // Nothing is at its address, so it cannot be frozen.
    let on = Request::SetFrozen { id: group, frozen: true };
    assert!(session.handle(on).is_err());
    assert_eq!(status(&session).groups[0].state, GroupState::On);
}

#[test]
fn entries_and_groups_are_copied_cut_and_pasted_as_text() {
    let session = attached();
    let value = AtomicI32::new(1);
    let address = Address(value.as_ptr() as u64).to_string();
    let kind = ValueType::Int;
    session.handle(Request::AddAddress { address, kind }).unwrap();
    let reply = session.handle(Request::AddGroup { parent: None, before: None, ids: Vec::new() });
    let Ok(Reply::AddGroup(group)) = reply else {
        panic!("{reply:?}");
    };
    let entry = status(&session).entries[0].id;
    let moving = Request::MoveEntries { ids: vec![entry], parent: Some(group), before: None };
    session.handle(moving).unwrap();
    session.handle(Request::SetFrozen { id: entry, frozen: true }).unwrap();

    // Copying changes nothing, and gives the text of a table file.
    let reply = session.handle(Request::CopyEntries { ids: vec![group] });
    let Ok(Reply::CopyEntries(text)) = reply else {
        panic!("{reply:?}");
    };
    assert!(text.contains("<GroupHeader>1</GroupHeader>") && text.contains("<CheatTable>"));
    assert_eq!(status(&session).entries.len(), 1);
    assert!(session.handle(Request::CopyEntries { ids: vec![] }).is_err());

    // Cutting stops the freeze: nothing is written to the value after it.
    let remove = Request::RemoveEntries { ids: vec![group] };
    session.handle(remove).unwrap();
    value.store(5, SeqCst);
    std::thread::sleep(Duration::from_millis(350));
    assert_eq!(value.load(SeqCst), 5);

    // Pasting brings back the group and its entry, as new ones and not frozen.
    let paste = |text: &str, parent| Request::PasteEntries { text: text.into(), parent, before: None };
    let reply = session.handle(paste(&text, None));
    let Ok(Reply::PasteEntries(added)) = reply else {
        panic!("{reply:?}");
    };
    let seen = status(&session);
    assert_eq!(added.len(), 1);
    assert_ne!(added[0], group);
    assert_eq!((seen.order.len(), seen.groups[0].id), (2, added[0]));
    assert_eq!(seen.entries[0].parent, Some(added[0]));
    assert!(!seen.entries[0].frozen);
    assert_eq!(seen.entries[0].value.as_deref(), Some("5"));

    // What is no table is refused, and so is a place that is not there.
    assert!(session.handle(paste("hello", None)).is_err());
    assert!(session.handle(paste(&text, Some(999))).is_err());
    assert_eq!(status(&session).order.len(), 2);
}
