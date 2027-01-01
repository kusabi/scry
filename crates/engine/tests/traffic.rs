//! How much one look costs on the pipe.
//! Run with `cargo test -p scry-engine --test traffic -- --ignored --nocapture`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]
#![allow(clippy::print_stdout, reason = "the numbers are the output")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, Reply, Request, Rows, Scope, Test, ValueType};

#[test]
#[ignore = "measures, and attaches to this process"]
fn sizes_of_the_looks() {
    let session = Session::start_in(None);
    let pid = std::process::id();
    session.handle(Request::Attach { pid }).unwrap();
    let size = |request: Request| match session.handle(request).unwrap() {
        Reply::Status(status) => serde_json::to_vec(&status).unwrap().len(),
        other => serde_json::to_vec(&other).unwrap().len(),
    };
    let rows = Some(Rows { from: 0, count: 40 });
    println!("idle, no table, no scan: {} bytes", size(Request::Status { rows: None }));

    let gold = Box::new(913_377_551_i32);
    let base = &raw const *gold as u64;
    for i in 0..300 {
        let address = format!("{:x}", base + i);
        let kind = ValueType::Int;
        let add = Request::AddAddress { address, kind };
        session.handle(add).unwrap();
    }
    println!("table of 300: {} bytes", size(Request::Status { rows: None }));

    let scan = Request::Scan {
        kind: ValueType::Int,
        test: Test::Exact("0".into()),
        scope: Scope::default(),
        notation: Default::default(),
        style: Default::default(),
        compare: Default::default(),
    };
    session.handle(scan).unwrap();
    loop {
        let Reply::Status(s) = session.handle(Request::Status { rows: None }).unwrap() else { panic!("not a status") };
        if s.progress.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    println!("table of 300 and 40 results: {} bytes", size(Request::Status { rows }));
    println!("processes: {} bytes", size(Request::Processes));
    let address = Address(base);
    println!("region: {} bytes", size(Request::Region { address }));
    session.close(true);
}
