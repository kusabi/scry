//! Passes requests on to the engine, which is a process of its own. Nothing is kept here.

use scry_protocol::{Address, Client, Reply, Request, Status, Want};
use std::sync::{Mutex, MutexGuard};
use tauri::State;
use tauri::ipc::Response;

/// In development the app is mostly closed to start a newer one, which goes on with the session.
const ENDS_WITH_APP: bool = !cfg!(debug_assertions);

/// The connection all windows share.
#[derive(Default)]
enum Connection {
    /// Until it is needed, and after it broke.
    #[default]
    None,
    Open(Client),
    /// The window was closed. A request that comes late must not start another engine.
    Closed,
}

#[derive(Default)]
pub struct Engine(Mutex<Connection>);

impl Engine {
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(&self, use_it: impl FnOnce(&mut Client) -> std::io::Result<T>) -> Result<T, String> {
        let mut connection = self.lock();
        let mut client = match std::mem::take(&mut *connection) {
            Connection::Open(client) => client,
            Connection::None => Client::connect().map_err(|e| format!("Cannot reach the engine: {e}"))?,
            Connection::Closed => {
                *connection = Connection::Closed;
                return Err("Scry is closing".into());
            }
        };
        // Not asked again by itself: the engine may have done it before the connection broke.
        let answer = use_it(&mut client).map_err(|e| format!("The engine is gone: {e}"))?;
        *connection = Connection::Open(client);
        Ok(answer)
    }

    /// Tells a stream what to watch, see `events.rs`.
    pub fn want(&self, stream: u64, want: &Want) -> Result<(), String> {
        self.with(|client| client.want(stream, want))??;
        Ok(())
    }

    /// How things are, without starting an engine to find out.
    fn status(&self) -> Option<Status> {
        let Connection::Open(client) = &mut *self.lock() else {
            return None;
        };
        match client.request(Request::Status { rows: None }) {
            Ok(Ok(Reply::Status(status))) => Some(status),
            _ => None,
        }
    }

    /// Whether closing would lose changes to the table.
    pub fn has_unsaved(&self) -> bool {
        self.status().is_some_and(|s| s.table.unsaved)
    }

    /// Whether closing would detach from a program that scripts or changed code are still in.
    pub fn leaves_patches(&self) -> bool {
        ENDS_WITH_APP
            && self.status().is_some_and(|s| {
                !(s.patches.is_empty() && s.scripts_on.is_empty()) && s.process.is_some_and(|process| process.running)
            })
    }

    /// The window was closed.
    pub fn leave(&self) {
        let connection = std::mem::replace(&mut *self.lock(), Connection::Closed);
        if let Connection::Open(client) = connection
            && ENDS_WITH_APP
        {
            client.leave();
        }
    }
}

// Async, or the window would stand still while the engine starts.
#[tauri::command(async)]
pub fn request(engine: State<Engine>, request: Request) -> Result<Reply, String> {
    engine.with(|client| client.request(request))?
}

/// Memory of the target, as bytes: see `Message::Read`.
#[tauri::command(async)]
pub fn memory(engine: State<Engine>, address: Address, length: usize) -> Result<Response, String> {
    let bytes = engine.with(|client| client.read_memory(address, length))??;
    Ok(Response::new(bytes))
}

/// The next request starts a new one. The session is lost.
#[tauri::command(async)]
pub fn stop_engine(engine: State<Engine>) {
    let mut connection = engine.lock();
    if let Connection::Open(client) = std::mem::take(&mut *connection) {
        client.stop();
    }
}
