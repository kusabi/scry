//! A stream: what a client wants to see is made every tick, and sent when it differs from what
//! was sent last. See `scry_protocol::watch`.

use crate::Engine;
use scry_protocol::{Bytes, Event, Reply, Request, Want};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Result, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often the status and the bytes are looked at, which is how late a change can be.
const TICK: Duration = Duration::from_millis(100);

/// What one thing that is watched was sent as.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Slot {
    Status,
    Bytes,
    Look(u32),
}

/// Serves a stream on this thread, until writing fails (the client went away) or `wants` is
/// closed. A want that comes replaces the one before, and all of it is sent again, once.
/// `alive` says whether the client is still there: nothing is written while nothing changes.
pub fn push(engine: Arc<Engine>, out: impl Write, wants: &Receiver<Want>, alive: &dyn Fn() -> bool) {
    Pusher { engine, out, sent: HashMap::new(), made: HashMap::new() }.run(wants, alive);
}

struct Pusher<W> {
    engine: Arc<Engine>,
    out: W,
    /// A hash of what was sent last.
    sent: HashMap<Slot, u64>,
    /// When a look was made last.
    made: HashMap<u32, Instant>,
}

impl<W: Write> Pusher<W> {
    fn run(mut self, wants: &Receiver<Want>, alive: &dyn Fn() -> bool) {
        let mut want = Want::default();
        // Looking at the status renews the lease of a stopped target: a dead client must not.
        while alive() {
            match wants.recv_timeout(TICK) {
                Ok(new) => {
                    // The latest one is what counts.
                    want = wants.try_iter().last().unwrap_or(new);
                    self.sent.clear();
                    self.made.clear();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // An error means that the client went away.
            if self.tick(&want).is_err() {
                return;
            }
        }
    }

    fn tick(&mut self, want: &Want) -> Result<()> {
        let rows = want.rows;
        if want.status
            && let Ok(Reply::Status(status)) = self.engine.handle(Request::Status { rows })
        {
            self.send(Slot::Status, &Event::Status(Box::new(status)), &[])?;
        }
        if let Some(Bytes { address, length }) = want.bytes {
            match self.engine.read_memory(address, length) {
                Ok(bytes) => self.send(Slot::Bytes, &Event::Bytes(bytes.len()), &bytes)?,
                Err(problem) => self.send(Slot::Bytes, &Event::BytesFailed(problem), &[])?,
            }
        }
        for look in &want.looks {
            let due = self.made.get(&look.key).is_none_or(|at| at.elapsed() >= Duration::from_millis(look.every));
            if !due {
                continue;
            }
            self.made.insert(look.key, Instant::now());
            let reply = if look.request.is_look() {
                self.engine.handle(look.request.clone())
            } else {
                Err("Only a request that looks can be watched".into())
            };
            let key = look.key;
            let reply = Box::new(reply);
            self.send(Slot::Look(key), &Event::Look { key, reply }, &[])?;
        }
        Ok(())
    }

    /// Writes the event, and what follows it, unless it is what was sent last.
    fn send(&mut self, slot: Slot, event: &Event, after: &[u8]) -> Result<()> {
        let mut line = serde_json::to_vec(event)?;
        line.push(b'\n');
        line.extend_from_slice(after);
        let mut hasher = DefaultHasher::new();
        line.hash(&mut hasher);
        let hash = hasher.finish();
        if self.sent.get(&slot) == Some(&hash) {
            return Ok(());
        }
        self.out.write_all(&line)?;
        self.sent.insert(slot, hash);
        Ok(())
    }
}
