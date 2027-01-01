//! Streams: what a client wants to see, and what the engine pushes. Requests are for what a person
//! does; looking at something is a stream, so that nothing is sent while nothing changes.
//!
//! - `Message::Watch` turns a connection into a stream. The client then only writes `Message::Want`,
//!   which is not answered, and the engine only writes `Event`s.
//! - Every tick, ten times a second, the engine makes what is wanted and sends what differs from
//!   what it sent last. Not an event for each change: one that is forgotten would leave the UI wrong.
//! - Memory is never JSON: its bytes follow `Event::Bytes`.
//! - The shell has one stream for all windows, and wants nothing for those that are hidden. So a
//!   visible window holds a stopped program, and a minimised one does not.
//! - A stream does not count as a client when the engine decides to end.

use crate::{Address, Reply, Request, Rows, Status};
use serde::{Deserialize, Serialize};

/// What the engine looks at, tick after tick, and tells a client when it differs.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Want {
    /// The status, with the results that are on screen if `rows` says which.
    pub status: bool,
    pub rows: Option<Rows>,
    /// Memory of the target, as `Message::Read` gives it.
    pub bytes: Option<Bytes>,
    /// Read-only requests: see `Request::is_look`.
    pub looks: Vec<Look>,
}

impl Want {
    pub fn is_empty(&self) -> bool {
        !self.status && self.bytes.is_none() && self.looks.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Bytes {
    pub address: Address,
    pub length: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    /// The client's own number for it: it comes back with each `Event::Look`.
    pub key: u32,
    pub request: Request,
    /// At least this long between two times it is made, in milliseconds.
    pub every: u64,
}

impl Request {
    /// Whether it only looks: nothing changes, so it may be made again and again for a `Want`.
    pub fn is_look(&self) -> bool {
        matches!(
            self,
            Request::Processes
                | Request::Status { .. }
                | Request::Messages
                | Request::Region { .. }
                | Request::FollowPath { .. }
                | Request::Text { .. }
                | Request::ScriptCheck
                | Request::Console
                | Request::Study
                | Request::Pointers(_)
                | Request::Known
                | Request::Suggested
                | Request::LookAt { .. }
                | Request::Follow(_)
                | Request::FindValue(_)
                | Request::Functions
                | Request::Connections { .. }
                | Request::Classes { .. }
                | Request::ClassDetails { .. }
                | Request::ClassUsers { .. }
                | Request::TraceRows { .. }
                | Request::Options
                | Request::ChangedCode
        )
    }
}

/// A line that the engine writes to a stream.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    Status(Box<Status>),
    Look {
        key: u32,
        reply: Box<Result<Reply, String>>,
    },
    /// Followed by that many bytes: the memory, then as many that are 1 where it could be read
    /// and 0 where not.
    Bytes(usize),
    /// The memory of `Want::bytes` cannot be read.
    BytesFailed(String),
}
