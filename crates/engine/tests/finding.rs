//! Finding code by what it names, calls or says, on the testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, CodeFind, CodeHit, Reply, Request, Rows, Status};
use scry_testbed::Testbed;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Engine = Arc<Session>;

fn attach(testbed: &Testbed) -> Engine {
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    engine
}

/// Searches, waits until it is done, and gives the rows.
fn find(engine: &Engine, find: CodeFind) -> Vec<CodeHit> {
    engine.handle(Request::FindCode { find }).unwrap();
    let start = Instant::now();
    loop {
        let Ok(Reply::Status(Status { code_search, .. })) = engine.handle(Request::Status { rows: None }) else {
            panic!("no status");
        };
        let search = code_search.unwrap();
        assert_eq!(search.error, None);
        if search.progress.is_none() {
            assert!(!search.cannot.is_empty());
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "still searching");
        std::thread::sleep(Duration::from_millis(5));
    }
    let rows = Rows { from: 0, count: 1000 };
    match engine.handle(Request::CodeResults(rows)).unwrap() {
        Reply::CodeResults(hits) => hits,
        other => panic!("{other:?}"),
    }
}

fn starts(hits: &[CodeHit]) -> Vec<Address> {
    hits.iter().filter_map(|h| Some(h.line.function.as_ref()?.start)).collect()
}

#[test]
#[ignore = "needs the testbed"]
fn code_that_uses_an_address_or_calls_a_function_is_found() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let (callee, caller) = (testbed.address("callee"), testbed.address("caller"));

    // Only `callee` and `show`, which prints it, name it.
    let address = Address(testbed.address("used"));
    let hits = find(&engine, CodeFind::Uses { address });
    let show = Address(testbed.address("show"));
    let mut found = starts(&hits);
    found.sort();
    let mut wanted = [Address(callee), show];
    wanted.sort();
    assert_eq!(found, wanted);
    assert!(hits.iter().all(|h| h.line.location.is_some()));

    // And only `caller` calls it.
    let address = Address(callee);
    let hits = find(&engine, CodeFind::Callers { address });
    let (calls, names): (Vec<_>, Vec<_>) = (hits.into_iter()).partition(|h| h.line.text.starts_with("call"));
    assert_eq!(starts(&calls), [Address(caller)]);
    // And `show` names it, as it prints where it is.
    assert!(names.iter().all(|h| h.line.text.starts_with("lea")), "{names:?}");

    // Asked again, from what was read before.
    let again = find(&engine, CodeFind::Callers { address });
    assert_eq!(again.len(), calls.len() + names.len());

    // Nothing names the middle of nowhere.
    let address = Address(testbed.address("used") + 1);
    assert!(find(&engine, CodeFind::Uses { address }).is_empty());
}

#[test]
#[ignore = "needs the testbed"]
fn code_that_refers_to_a_text_is_found_in_both_encodings() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let texts = Address(testbed.address("texts"));

    let hits = find(&engine, CodeFind::Text { text: "NOT ENOUGH".into() });
    let ours: Vec<_> = hits.iter().filter(|h| h.line.function.as_ref().map(|f| f.start) == Some(texts)).collect();
    assert_eq!(ours.len(), 1, "{hits:#?}");
    let text = ours[0].text.as_ref().unwrap();
    assert_eq!((text.text.as_str(), text.wide), ("Not enough gold", false));

    let hits = find(&engine, CodeFind::Text { text: "of mana".into() });
    let ours: Vec<_> = hits.iter().filter(|h| h.line.function.as_ref().map(|f| f.start) == Some(texts)).collect();
    assert_eq!(ours.len(), 1, "{hits:#?}");
    let text = ours[0].text.as_ref().unwrap();
    assert_eq!((text.text.as_str(), text.wide), ("Out of mana", true));
}
