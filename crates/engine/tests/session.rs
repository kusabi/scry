//! A session on a real process: this test itself.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Edit, HitRow, Notation, Reply, Request, Rows, Scope, Status, Style, Test, ValueType};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU16, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

fn status(session: &Arc<Session>) -> Status {
    match session.handle(Request::Status { rows: None }) {
        Ok(Reply::Status(status)) => status,
        other => panic!("{other:?}"),
    }
}

/// Scans and waits until it is done.
fn scan(session: &Arc<Session>, test: Test) -> Status {
    let request = Request::Scan {
        kind: ValueType::Int,
        test,
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    };
    session.handle(request).unwrap();
    finished(session)
}

/// Waits until the scan that runs is done.
fn finished(session: &Arc<Session>) -> Status {
    let start = Instant::now();
    loop {
        let status = status(session);
        if status.progress.is_none() {
            assert_eq!(status.scan_error, None);
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "still scanning");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn results(session: &Arc<Session>) -> Vec<HitRow> {
    match session.handle(Request::Results(Rows { from: 0, count: 1000 })) {
        Ok(Reply::Results(rows)) => rows,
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
fn scan_undo_edit_and_freeze() {
    let session = attached();
    let gold = Box::new(AtomicI32::new(731_902_455));
    let address = Address(gold.as_ptr() as u64);

    let found = scan(&session, Test::Exact(gold.load(SeqCst).to_string())).scan;
    let first = found.unwrap();
    assert!(!first.can_undo);
    assert!(results(&session).iter().any(|row| row.address == address));

    gold.fetch_add(5, SeqCst);
    let next = scan(&session, Test::IncreasedBy("5".into())).scan.unwrap();
    assert_ne!(next.id, first.id);
    let rows = results(&session);
    let row = rows.iter().find(|row| row.address == address).unwrap();
    assert_eq!(row.previous, "731902460");

    session.handle(Request::UndoScan).unwrap();
    let undone = status(&session).scan.unwrap();
    assert_eq!((undone.count, undone.can_undo), (first.count, false));

    let addresses = vec![address];
    session.handle(Request::AddResults { addresses }).unwrap();
    let id = status(&session).entries[0].id;
    let edit = Edit::Value("42".into());
    session.handle(Request::EditEntry { id, edit }).unwrap();
    assert_eq!(gold.load(SeqCst), 42);

    session.handle(Request::SetFrozen { id, frozen: true }).unwrap();
    gold.store(1, SeqCst);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(gold.load(SeqCst), 42);
    session.handle(Request::RemoveEntries { ids: vec![id] }).unwrap();
    assert!(status(&session).entries.is_empty());
}

#[test]
fn write_to_results_and_remove_some() {
    let session = attached();
    let (one, two) = (Box::new(AtomicI32::new(731_902_457)), Box::new(AtomicI32::new(731_902_457)));
    let (a, b) = (Address(one.as_ptr() as u64), Address(two.as_ptr() as u64));
    let found = scan(&session, Test::Exact("731902457".into())).scan.unwrap();
    let rows = results(&session);
    assert!(rows.iter().all(|row| row.first == Some(row.previous.clone())));
    assert!(rows.iter().any(|row| row.address == a));

    // Address 8 cannot be written: that is counted, and the others are written.
    let request = Request::WriteResults { addresses: vec![a, Address(8), b], value: "12".into() };
    assert!(matches!(session.handle(request).unwrap(), Reply::WriteResults(1)));
    assert_eq!((one.load(SeqCst), two.load(SeqCst)), (12, 12));
    let request = Request::WriteResults { addresses: vec![a], value: "nonsense".into() };
    assert!(session.handle(request).is_err());

    let addresses = vec![a, b];
    session.handle(Request::RemoveResults { addresses }).unwrap();
    let left = status(&session).scan.unwrap();
    assert_eq!((left.count, left.can_undo), (found.count - 2, true));
    assert!(results(&session).iter().all(|row| row.address != a));
    session.handle(Request::UndoScan).unwrap();
    assert_eq!(status(&session).scan.unwrap().count, found.count);
    assert!(results(&session).iter().any(|row| row.address == b));
}

#[test]
fn hexadecimal_and_unsigned() {
    let session = attached();
    let flags = Box::new(AtomicI32::new(0xC0DE_F00Du32 as i32));
    let address = Address(flags.as_ptr() as u64);
    let request = Request::Scan {
        kind: ValueType::Int,
        test: Test::Exact("c0def00d".into()),
        scope: Scope::default(),
        notation: Notation::Hex,
        style: Default::default(),
        compare: Default::default(),
    };
    session.handle(request).unwrap();
    let state = finished(&session).scan.unwrap();
    assert_eq!(state.notation, Notation::Hex);
    let rows = results(&session);
    let row = rows.iter().find(|row| row.address == address).unwrap();
    assert_eq!(row.value.as_deref(), Some("C0DEF00D"));

    // The next scan stays hexadecimal, and compares without a sign.
    flags.store(-1, SeqCst);
    let found = scan(&session, Test::Bigger("F0000000".into()));
    assert_eq!(found.scan.unwrap().notation, Notation::Hex);
    assert!(results(&session).iter().any(|row| row.address == address));

    let addresses = vec![address];
    session.handle(Request::AddResults { addresses }).unwrap();
    let entry = status(&session).entries[0].clone();
    assert_eq!(entry.value.as_deref(), Some("FFFFFFFF"));
    let id = entry.id;
    let edit = |edit| session.handle(Request::EditEntry { id, edit }).unwrap();
    edit(Edit::Notation(Notation::Unsigned));
    assert_eq!(status(&session).entries[0].value.as_deref(), Some("4294967295"));
    edit(Edit::Notation(Notation::Hex));
    edit(Edit::Value("1F".into()));
    assert_eq!(flags.load(SeqCst), 0x1F);
    edit(Edit::Notation(Notation::Signed));
    assert_eq!(status(&session).entries[0].value.as_deref(), Some("31"));
}

#[test]
fn big_endian_numbers_are_kept_by_their_entry() {
    let session = attached();
    // 0x13579BDF, with its most significant byte first.
    let console = Box::new(AtomicU32::new(0x1357_9BDFu32.swap_bytes()));
    let address = Address(console.as_ptr() as u64);
    let style = Style { big_endian: true, ..Style::default() };
    let request = Request::Scan {
        kind: ValueType::Int,
        test: Test::Exact("324508639".into()),
        scope: Scope::default(),
        notation: Default::default(),
        style,
        compare: Default::default(),
    };
    session.handle(request).unwrap();
    let state = finished(&session).scan.unwrap();
    assert_eq!(state.style, style);
    let rows = results(&session);
    let row = rows.iter().find(|row| row.address == address).unwrap();
    assert_eq!(row.value.as_deref(), Some("324508639"));

    // The next scan keeps the order, and compares numbers.
    console.store(0x1357_9BE0u32.swap_bytes(), SeqCst);
    let found = scan(&session, Test::IncreasedBy("1".into()));
    assert_eq!(found.scan.unwrap().style, style);
    assert!(results(&session).iter().any(|row| row.address == address));

    let addresses = vec![address];
    session.handle(Request::AddResults { addresses }).unwrap();
    let entry = status(&session).entries[0].clone();
    assert_eq!((entry.style, entry.value.as_deref()), (style, Some("324508640")));
    let edit = Edit::Value("1".into());
    session.handle(Request::EditEntry { id: entry.id, edit }).unwrap();
    assert_eq!(console.load(SeqCst), 0x0100_0000);
}

#[test]
fn utf16_text_ignoring_case_is_kept_by_its_entry() {
    let session = attached();
    let text: Vec<AtomicU16> = "Zephyr Quill".encode_utf16().map(AtomicU16::new).collect();
    let address = Address(text.as_ptr() as u64);
    let style = Style { utf16: true, ignore_case: true, ..Style::default() };
    let request = Request::Scan {
        kind: ValueType::Text,
        test: Test::Exact("zEPHYR quill".into()),
        scope: Scope::default(),
        notation: Default::default(),
        style,
        compare: Default::default(),
    };
    session.handle(request).unwrap();
    finished(&session);
    let rows = results(&session);
    let row = rows.iter().find(|row| row.address == address).unwrap();
    assert_eq!(row.value.as_deref(), Some("Zephyr Quill"));

    let addresses = vec![address];
    session.handle(Request::AddResults { addresses }).unwrap();
    let entry = status(&session).entries[0].clone();
    // How it is kept, not how it was searched for.
    assert!(entry.style.utf16 && !entry.style.ignore_case);
    assert_eq!(entry.length, 24);
    let edit = Edit::Value("Quill".into());
    session.handle(Request::EditEntry { id: entry.id, edit }).unwrap();
    let now: String = (text.iter()).map(|unit| char::from_u32(u32::from(unit.load(SeqCst))).unwrap_or('?')).collect();
    assert_eq!(now, "Quill\0 Quill");
}

#[test]
fn mistakes_are_refused_at_once() {
    let session = Session::start_in(None);
    let request = |test| Request::Scan {
        kind: ValueType::Int,
        test,
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    };
    let exact = |text: &str| request(Test::Exact(text.into()));
    assert_eq!(session.handle(exact("1")).unwrap_err(), "Attach to a game first");

    let session = attached();
    assert!(session.handle(exact("abc")).unwrap_err().contains("abc"));
    assert!(session.handle(request(Test::Changed)).is_err());
    assert!(session.handle(Request::UndoScan).is_err());
    let address = "xyz".to_string();
    let kind = ValueType::Int;
    assert!(session.handle(Request::AddAddress { address, kind }).is_err());
    assert!(status(&session).progress.is_none());
}

#[test]
fn a_new_scan_drops_the_one_that_runs() {
    let session = attached();
    let request = Request::Scan {
        kind: ValueType::Byte,
        test: Test::Unknown,
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    };
    session.handle(request).unwrap();
    session.handle(Request::NewScan).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let status = status(&session);
    assert!(status.scan.is_none() && status.progress.is_none() && status.scan_error.is_none());
}

#[test]
fn a_table_is_saved_and_opened() {
    let folder = std::env::temp_dir().join(format!("scry-tables-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("gold.CT").display().to_string();
    let save = |path: Option<&str>, overwrite| Request::SaveTable { path: path.map(Into::into), overwrite };
    let open = |discard| Request::OpenTable { path: path.clone(), discard };
    let session = attached();
    let add = Request::AddAddress { address: "1234".into(), kind: ValueType::Int };
    session.handle(add.clone()).unwrap();
    assert!(status(&session).table.unsaved);
    assert!(session.handle(Request::NewTable { discard: false }).is_err());
    assert!(session.handle(save(None, false)).is_err());
    assert!(session.handle(save(Some("gold.CT"), false)).is_err());

    let saved = session.handle(save(Some(&path), false));
    assert!(matches!(saved, Ok(Reply::SaveTable(true))), "{saved:?}");
    let table = status(&session).table;
    assert_eq!((table.path, table.unsaved), (Some(path.clone()), false));
    assert_eq!(table.recent, std::slice::from_ref(&path));

    // Something else changes the file: it is not overwritten unless told to.
    let mut text = std::fs::read_to_string(&path).unwrap();
    text = text.replace("No description", "Theirs");
    std::fs::write(&path, &text).unwrap();
    session.handle(add).unwrap();
    let kept = session.handle(save(None, false));
    assert!(matches!(kept, Ok(Reply::SaveTable(false))), "{kept:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    // Opened, it replaces the table. Nothing needs a process but values.
    assert!(session.handle(open(false)).is_err());
    let other = Session::start_in(None);
    other.handle(open(false)).unwrap();
    let opened = status(&other);
    assert_eq!(opened.entries[0].description, "Theirs");
    assert_eq!((opened.entries[0].value.as_deref(), opened.table.unsaved), (None, false));
    let id = opened.entries[0].id;
    let edit = Edit::Description("Mine".into());
    other.handle(Request::EditEntry { id, edit }).unwrap();
    assert!(status(&other).table.unsaved);
    let saved = other.handle(save(None, false));
    assert!(matches!(saved, Ok(Reply::SaveTable(true))), "{saved:?}");
    // Another file that is there already is not overwritten either.
    other.handle(Request::NewTable { discard: false }).unwrap();
    let kept = other.handle(save(Some(&path), false));
    assert!(matches!(kept, Ok(Reply::SaveTable(false))), "{kept:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn one_value_for_several_entries() {
    let session = attached();
    let (first, second) = (AtomicI32::new(1), AtomicI32::new(2));
    for value in [&first, &second] {
        let address = Address(value.as_ptr() as u64).to_string();
        let kind = ValueType::Int;
        session.handle(Request::AddAddress { address, kind }).unwrap();
    }
    // The third is in a module that is not loaded: it cannot be set.
    let address = "gone.dll+10".to_string();
    let kind = ValueType::Int;
    session.handle(Request::AddAddress { address, kind }).unwrap();
    let ids: Vec<u64> = status(&session).entries.iter().map(|e| e.id).collect();

    let value = "77".to_string();
    let reply = session.handle(Request::SetValues { ids: ids.clone(), value });
    let Ok(Reply::SetValues(failures)) = reply else {
        panic!("{reply:?}");
    };
    assert_eq!((first.load(SeqCst), second.load(SeqCst)), (77, 77));
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].id, ids[2]);
    assert!(failures[0].reason.contains("gone.dll"), "{failures:?}");

    // A value that is not a number fails for all, each with its reason.
    let value = "abc".to_string();
    let reply = session.handle(Request::SetValues { ids, value });
    let Ok(Reply::SetValues(failures)) = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(failures.len(), 3);
    assert_eq!(first.load(SeqCst), 77);
}
