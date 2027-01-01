//! What the live tests of a stopped program share.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]
#![allow(dead_code, reason = "each test file uses some of it")]

use scry_engine::Engine as Session;
use scry_protocol::{Address, BreakKind, Reply, Request, Status};
use scry_testbed::Testbed;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type Engine = Arc<Session>;

pub fn attach(testbed: &Testbed) -> Engine {
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: testbed.pid() }).unwrap();
    engine
}

pub fn ask(engine: &Engine, request: Request) -> Reply {
    engine.handle(request).unwrap()
}

pub fn status(engine: &Engine) -> Status {
    match ask(engine, Request::Status { rows: None }) {
        Reply::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

pub fn add(engine: &Engine, address: u64, kind: BreakKind) -> u64 {
    add_when(engine, address, kind, None).unwrap()
}

/// A breakpoint that only stops the program when `condition` holds.
pub fn add_when(engine: &Engine, address: u64, kind: BreakKind, condition: Option<&str>) -> Result<u64, String> {
    let request =
        Request::AddBreakpoint { address: Address(address), size: 4, kind, condition: condition.map(str::to_string) };
    match engine.handle(request) {
        Ok(Reply::Breakpoint(id)) => Ok(id),
        Ok(other) => panic!("{other:?}"),
        Err(error) => Err(error.to_string()),
    }
}

/// Waits until the program stands still.
pub fn stopped(engine: &Engine) -> Status {
    let start = Instant::now();
    loop {
        let status = status(engine);
        if status.paused.is_some() {
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "not stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn registers(engine: &Engine) -> scry_protocol::RegistersView {
    match ask(engine, Request::Registers) {
        Reply::Registers(view) => view,
        other => panic!("{other:?}"),
    }
}

/// All digits of a register, by its name.
pub fn register(view: &scry_protocol::RegistersView, name: &str) -> String {
    let all = view.general.iter().chain(&view.x87).chain(&view.vector);
    all.chain(&view.control).find(|r| r.name == name).unwrap().hex.clone()
}
