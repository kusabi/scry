//! A stream sends what changed and nothing else, see `watch.rs` of the protocol.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic is how a test fails")]

use scry_protocol::{Address, Bytes, Client, Look, PROTOCOL, Pushed, Reply, Request, ValueType, Want, pipe_name};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const ENGINE: &str = env!("CARGO_BIN_EXE_scry-engine");

/// What arrives within `time`.
fn within(events: &Receiver<Pushed>, time: Duration) -> Vec<Pushed> {
    let end = Instant::now() + time;
    let mut got = Vec::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match events.recv_timeout(left) {
            Ok(pushed) => got.push(pushed),
            Err(_) => break,
        }
    }
    got
}

fn count(got: &[Pushed], what: impl Fn(&Pushed) -> bool) -> usize {
    got.iter().filter(|p| what(p)).count()
}

// In the program's image, whose regions stay as they are. The test's heap grows while it runs.
static STILL: i32 = 0;

// One test: its steps are about one engine.
#[test]
fn a_stream_sends_only_what_changes() {
    // SAFETY: before any other thread reads or starts anything.
    unsafe { std::env::set_var("SCRY_PIPE", format!("scry-stream-{}", std::process::id())) };
    // A stream that stalls would otherwise hang the run for ever.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        eprintln!("the stream test stalled");
        std::process::exit(1);
    });
    // An engine left running holds the output of the test run, which then never ends.
    struct Stops;
    impl Drop for Stops {
        fn drop(&mut self) {
            Client::stop_running(&pipe_name()).ok();
        }
    }
    let _stops = Stops;
    let connect = || Client::connect_with(&pipe_name(), Path::new(ENGINE)).unwrap();
    let mut client = connect();
    assert_eq!(client.hello.protocol, PROTOCOL);
    client.request(Request::Attach { pid: std::process::id() }).unwrap().unwrap();

    let gold = Box::new(913_377_551_i32);
    let address = Address(&raw const *gold as u64);
    let (mut events, stream, _) = connect().watch().unwrap();
    let (send, receive) = channel();
    std::thread::spawn(move || {
        loop {
            match events.wait() {
                Ok(pushed) => send.send(pushed).ok(),
                Err(e) => break eprintln!("the stream ended: {e}"),
            };
        }
    });

    // Nothing is said before it is asked for.
    assert!(within(&receive, Duration::from_millis(400)).is_empty());

    let mut want = Want {
        status: true,
        rows: None,
        bytes: Some(Bytes { address, length: 4 }),
        looks: vec![Look {
            key: 7,
            request: Request::Region { address: Address(&raw const STILL as u64) },
            every: 100,
        }],
    };
    client.want(stream, &want).unwrap().unwrap();
    // Things settle in the first moments, after attaching: modules are found, for one.
    let mut first = within(&receive, Duration::from_millis(600));
    loop {
        let more = within(&receive, Duration::from_millis(500));
        if more.is_empty() {
            break;
        }
        first.extend(more);
    }
    assert!(count(&first, |p| matches!(p, Pushed::Status(_))) >= 1);
    assert!(count(&first, |p| matches!(p, Pushed::Look { key: 7, .. })) >= 1);
    let bytes = first.iter().find_map(|p| match p {
        Pushed::Bytes(bytes) => Some(bytes),
        _ => None,
    });
    // The memory, then the mask of what was readable.
    assert_eq!(&bytes.unwrap()[..4], &913_377_551_i32.to_le_bytes());

    // Nothing changes: nothing comes, though the engine looks every tick.
    assert!(within(&receive, Duration::from_millis(800)).is_empty());

    // A change shows within a few ticks, and as a status only.
    let add = Request::AddAddress { address: format!("{:x}", address.0), kind: ValueType::Int };
    client.request(add).unwrap().unwrap();
    let changed = within(&receive, Duration::from_millis(500));
    // More than one if the change settles over two ticks, as whether the table is saved does.
    assert!(!changed.is_empty());
    assert!(changed.iter().all(|p| matches!(p, Pushed::Status(_))));

    // A request that changes things cannot be watched.
    want.looks[0].request = Request::Detach { keep_patches: false };
    want.status = false;
    want.bytes = None;
    client.want(stream, &want).unwrap().unwrap();
    let refused = within(&receive, Duration::from_millis(400));
    assert!(matches!(
        refused.as_slice(),
        [Pushed::Look { key: 7, reply }] if reply.is_err()
    ));

    // Wanting nothing is silence, and the engine is still there.
    client.want(stream, &Want::default()).unwrap().unwrap();
    client.request(Request::Processes).unwrap().unwrap();
    assert!(within(&receive, Duration::from_millis(400)).is_empty());
    assert!(matches!(client.request(Request::Status { rows: None }).unwrap(), Ok(Reply::Status(_))));
    client.stop();
}
