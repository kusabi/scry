//! The engine as a process: it serves the engine to all clients over a named pipe.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use scry_engine::{Engine, push};
use scry_protocol::{Hello, Message, PROTOCOL, Want, build_of, pipe_name};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::process::exit;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};
use windows::core::{HSTRING, Owned};

/// How long the engine stays without a client. In development long enough to build and start one.
const LINGER: Duration = Duration::from_secs(if cfg!(debug_assertions) { 600 } else { 30 });

struct Clients {
    count: usize,
    /// The streams that run, by number, and where to send what each one watches.
    wanted: HashMap<u64, Sender<Want>>,
    /// How many were started.
    streams: u64,
    /// When the last one came or went.
    changed: Instant,
}

fn main() {
    let name = HSTRING::from(pipe_name());
    // Only one engine can be the first. Another one that starts at the same time ends here.
    let Ok(mut pipe) = listen(&name, true) else { exit(1) };
    let engine = Engine::start();
    let clients =
        Arc::new(Mutex::new(Clients { count: 0, wanted: HashMap::new(), streams: 0, changed: Instant::now() }));
    let watched = clients.clone();
    let idle = engine.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let clients = lock(&watched);
            if clients.count == 0 && clients.changed.elapsed() > LINGER {
                end(&idle, false);
            }
        }
    });

    loop {
        // SAFETY: the handle is ours, and open.
        let connected = match unsafe { ConnectNamedPipe(*pipe, None) } {
            Ok(()) => true,
            Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
        };
        // Made before this client is served, so that the next one finds a pipe.
        let next = listen(&name, false).unwrap_or_else(|_| end(&engine, false));
        let this = std::mem::replace(&mut pipe, next);
        if connected {
            // SAFETY: the file closes the handle from now on, as it is taken from `Owned`.
            let file = unsafe { File::from_raw_handle(this.0) };
            std::mem::forget(this);
            let (engine, clients) = (engine.clone(), clients.clone());
            count(&clients, 1);
            std::thread::spawn(move || {
                let gone = Gone::new(clients, engine.clone());
                // An error means that the client went away.
                serve(file, &engine, &gone).ok();
            });
        }
    }
}

/// Windows lets only this user, administrators and the system write to it.
fn listen(name: &HSTRING, first: bool) -> Result<Owned<HANDLE>> {
    let mut open = PIPE_ACCESS_DUPLEX;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let room = 1 << 16;
    // SAFETY: a new pipe, that is ours.
    let pipe = unsafe {
        let most = PIPE_UNLIMITED_INSTANCES;
        Owned::new(CreateNamedPipeW(name, open, mode, most, room, room, 0, None))
    };
    if pipe.is_invalid() {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(pipe)
}

/// The target must be left in good order first, however long that takes. `is_asked`: see `Engine::close`.
fn end(engine: &Engine, is_asked: bool) -> ! {
    engine.close(is_asked);
    exit(0)
}

fn lock(clients: &Mutex<Clients>) -> MutexGuard<'_, Clients> {
    clients.lock().unwrap_or_else(|e| e.into_inner())
}

fn count(clients: &Mutex<Clients>, by: isize) {
    let mut clients = lock(clients);
    clients.count = clients.count.saturating_add_signed(by);
    clients.changed = Instant::now();
}

/// Counts a client out, also when serving it panics.
struct Gone {
    clients: Arc<Mutex<Clients>>,
    engine: Arc<Engine>,
    /// Streams are not counted: the app holds one for as long as it lives, and the engine must
    /// still end when the last client that does something leaves.
    counted: AtomicBool,
}

impl Gone {
    fn new(clients: Arc<Mutex<Clients>>, engine: Arc<Engine>) -> Self {
        Gone { clients, engine, counted: AtomicBool::new(true) }
    }

    /// For a connection that became a stream.
    fn uncount(&self) {
        if self.counted.swap(false, Relaxed) {
            count(&self.clients, -1);
        }
    }
}

impl Drop for Gone {
    fn drop(&mut self) {
        if !self.counted.load(Relaxed) {
            return;
        }
        count(&self.clients, -1);
        // A program that the last client stopped must not stand for ever: a crashed app is this.
        if lock(&self.clients).count == 0 {
            self.engine.no_clients();
        }
    }
}

fn serve(file: File, engine: &Arc<Engine>, gone: &Gone) -> Result<()> {
    let clients = &gone.clients;
    let mut pipe = BufReader::new(file);
    let mut line = String::new();
    loop {
        line.clear();
        if pipe.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let out = pipe.get_mut();
        match serde_json::from_str(&line) {
            Ok(Message::Watch) => {
                gone.uncount();
                let (send, wants) = channel();
                let stream = {
                    let mut clients = lock(clients);
                    clients.streams += 1;
                    let stream = clients.streams;
                    clients.wanted.insert(stream, send);
                    stream
                };
                // This connection is only written to from now on, by this thread.
                let ended = answer(out, &Ok(stream));
                if ended.is_ok() {
                    // A client that crashed while the target is stopped must not keep it so:
                    // looking renews the lease, so a stream that nobody reads must end.
                    let handle = HANDLE(out.as_raw_handle());
                    // SAFETY: the handle is open for as long as `out` is, which outlives this.
                    let alive = || unsafe { PeekNamedPipe(handle, None, 0, None, None, None) }.is_ok();
                    push(engine.clone(), &mut *out, &wants, &alive);
                }
                lock(clients).wanted.remove(&stream);
                return ended;
            }
            Ok(Message::Want { stream, want }) => {
                let sent = lock(clients).wanted.get(&stream).map(|s| s.send(want));
                let result = match sent {
                    Some(Ok(())) => Ok(()),
                    _ => Err("No such stream".to_string()),
                };
                answer(out, &result)?;
            }
            Ok(Message::Do(request)) => answer(out, &engine.handle(request))?,
            Ok(Message::Read { address, length }) => {
                let read = engine.read_memory(address, length);
                answer(out, &read.as_ref().map(Vec::len).map_err(String::clone))?;
                if let Ok(bytes) = read {
                    out.write_all(&bytes)?;
                }
            }
            Ok(Message::Hello) => {
                let hello = Hello {
                    protocol: PROTOCOL,
                    pid: std::process::id(),
                    build: std::env::current_exe().map_or(0, |exe| build_of(&exe)),
                };
                answer(out, &Ok(hello))?;
            }
            Ok(Message::Leave) => {
                answer(out, &Ok(()))?;
                if lock(clients).count <= 1 {
                    end(engine, true);
                }
            }
            Ok(Message::Stop) => {
                answer(out, &Ok(()))?;
                end(engine, true);
            }
            Err(e) => answer::<()>(out, &Err(format!("Not a request: {e}")))?,
        }
    }
}

fn answer<T: Serialize>(out: &mut File, answer: &Result<T, String>) -> Result<()> {
    let mut line = serde_json::to_vec(answer)?;
    line.push(b'\n');
    Ok(out.write_all(&line)?)
}
