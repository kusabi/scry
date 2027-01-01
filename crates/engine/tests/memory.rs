//! Looking at memory and changing it, on the testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Reply, Request, Status, ValueType};
use scry_testbed::Testbed;
use std::sync::Arc;

fn attach(testbed: &Testbed) -> Arc<Session> {
    let session = Session::start_in(None);
    session.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    session
}

fn write(session: &Arc<Session>, address: Address, value: &str) -> Result<Reply, String> {
    session.handle(Request::Write { address, kind: None, value: value.into(), length: None })
}

fn status(session: &Arc<Session>) -> Status {
    match session.handle(Request::Status { rows: None }).unwrap() {
        Reply::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs the testbed"]
fn bytes_are_read_written_and_put_back() {
    let mut testbed = Testbed::start();
    let session = attach(&testbed);
    let gold = Address(testbed.address("gold"));
    let guard = Address(testbed.address("guard"));
    let value = testbed.value("gold");

    let look = session.read_memory(gold, 4).unwrap();
    assert_eq!(look[..4], value.parse::<u32>().unwrap().to_le_bytes());
    assert_eq!(look[4..], [1; 4]);
    // A guard page shows as unreadable, and is not touched: else the second look would read it.
    for _ in 0..2 {
        assert_eq!(session.read_memory(guard, 2).unwrap(), [0; 4]);
    }
    assert!(write(&session, guard, "01").is_err());
    assert_eq!(session.read_memory(guard, 1).unwrap(), [0; 2]);

    write(&session, gold, "07 00 00 00").unwrap();
    write(&session, gold, "09").unwrap();
    assert_eq!(testbed.value("gold"), "9");
    assert_eq!(status(&session).undoable, 2);
    session.handle(Request::UndoWrite).unwrap();
    assert_eq!(testbed.value("gold"), "7");
    session.handle(Request::UndoWrite).unwrap();
    assert_eq!(testbed.value("gold"), value);
    assert!(session.handle(Request::UndoWrite).is_err());

    session.handle(Request::AddRange { address: gold, kind: ValueType::Text, length: 3 }).unwrap();
    assert_eq!(status(&session).entries[0].kind, ValueType::Text);
    testbed.is_well();
}
