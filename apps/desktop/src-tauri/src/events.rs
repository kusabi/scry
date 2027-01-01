//! What windows want to see, merged and told to the engine, and what the engine pushes, passed on
//! to the windows that want it. See `watch.rs` of the protocol. Nothing is kept here that the engine
//! does not tell again after a restart.

use crate::engine::Engine;
use scry_protocol::{Address, Build, Bytes, Client, Look, Pushed, Request, Rows, Want};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

/// How long before the stream is made again after it broke.
const PAUSE: Duration = Duration::from_millis(500);
/// How often it is looked up whether the engine was built again. That reads a file, not the pipe.
const OUTDATED: Duration = Duration::from_secs(2);

type To = Channel<InvokeResponseBody>;

struct Watching {
    /// The engine's number for it, as the window's names are only its own.
    key: u32,
    request: Request,
    every: u64,
    to: To,
}

/// What one window wants to see.
struct Interest {
    /// Not minimised: a window that is not seen wants nothing.
    visible: bool,
    status: Option<(Option<Rows>, To)>,
    bytes: Option<(Bytes, To)>,
    looks: HashMap<String, Watching>,
}

#[derive(Default)]
struct Inner {
    windows: HashMap<String, Interest>,
    /// The number the engine gave the stream, while there is one.
    stream: Option<u64>,
    build: Option<Build>,
    outdated: bool,
    keys: u32,
    /// The window was closed: no stream is made again.
    closed: bool,
}

#[derive(Default)]
pub struct Events {
    inner: Mutex<Inner>,
    /// What is told to the engine goes one at a time, in the order it was merged.
    sending: Mutex<()>,
}

fn json(text: String) -> InvokeResponseBody {
    InvokeResponseBody::Json(text)
}

impl Events {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the windows that are seen want, as one.
    fn merged(&self) -> (Option<u64>, Want) {
        let inner = self.lock();
        let mut want = Want::default();
        for interest in inner.windows.values().filter(|i| i.visible) {
            if let Some((rows, _)) = &interest.status {
                want.status = true;
                want.rows = want.rows.or(*rows);
            }
            if let Some((bytes, _)) = &interest.bytes {
                want.bytes.get_or_insert(*bytes);
            }
            for watching in interest.looks.values() {
                want.looks.push(Look { key: watching.key, request: watching.request.clone(), every: watching.every });
            }
        }
        (inner.stream, want)
    }

    /// Tells the engine what is wanted now.
    fn sync(&self, engine: &Engine) {
        let _one = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(stream), want) = self.merged() {
            // If it fails the stream is broken, and is made again with the want of that time.
            engine.want(stream, &want).ok();
        }
    }

    fn change(&self, engine: &Engine, label: &str, edit: impl FnOnce(&mut Interest, &mut u32)) {
        {
            let mut inner = self.lock();
            let Inner { windows, keys, .. } = &mut *inner;
            let interest = windows.entry(label.into()).or_insert(Interest {
                visible: true,
                status: None,
                bytes: None,
                looks: HashMap::new(),
            });
            edit(interest, keys);
        }
        self.sync(engine);
    }

    pub fn visible(&self, engine: &Engine, label: &str, visible: bool) {
        self.change(engine, label, |interest, _| interest.visible = visible);
    }

    /// The window is gone.
    pub fn forget(&self, engine: &Engine, label: &str) {
        self.lock().windows.remove(label);
        self.sync(engine);
    }

    /// The app is closing: the engine going away is not a reason to make a stream.
    pub fn close(&self) {
        self.lock().closed = true;
    }

    /// Passes on what the engine pushed.
    fn route(&self, pushed: Pushed) {
        let inner = self.lock();
        let seen = || inner.windows.values().filter(|i| i.visible);
        match pushed {
            Pushed::Status(status) => {
                let Ok(text) = serde_json::to_string(&status) else {
                    return;
                };
                for (_, to) in seen().filter_map(|i| i.status.as_ref()) {
                    to.send(json(text.clone())).ok();
                }
            }
            Pushed::Look { key, reply } => {
                let Ok(text) = serde_json::to_string(&reply) else {
                    return;
                };
                let found = seen().flat_map(|i| i.looks.values()).find(|w| w.key == key);
                if let Some(watching) = found {
                    watching.to.send(json(text)).ok();
                }
            }
            Pushed::Bytes(bytes) => {
                for (_, to) in seen().filter_map(|i| i.bytes.as_ref()) {
                    to.send(InvokeResponseBody::Raw(bytes.clone())).ok();
                }
            }
            Pushed::BytesFailed(problem) => {
                let text = serde_json::to_string(&problem).unwrap_or_default();
                for (_, to) in seen().filter_map(|i| i.bytes.as_ref()) {
                    to.send(json(text.clone())).ok();
                }
            }
        }
    }

    /// Keeps a stream to the engine, and makes it again when it breaks, for as long as the app
    /// lives. Runs on a thread of its own.
    pub fn run(&self, app: &AppHandle) {
        let engine = app.state::<Engine>();
        loop {
            if self.lock().closed {
                return;
            }
            let lost = match Client::connect().and_then(Client::watch) {
                Ok((mut events, stream, build)) => {
                    {
                        let mut inner = self.lock();
                        inner.stream = Some(stream);
                        inner.build = Some(build);
                    }
                    app.emit("engine-found", ()).ok();
                    self.sync(&engine);
                    let lost = loop {
                        match events.wait() {
                            Ok(pushed) => self.route(pushed),
                            Err(e) => break e,
                        }
                    };
                    self.lock().stream = None;
                    lost.to_string()
                }
                Err(e) => format!("Cannot reach the engine: {e}"),
            };
            if self.lock().closed {
                return;
            }
            app.emit("engine-lost", lost).ok();
            std::thread::sleep(PAUSE);
        }
    }

    /// Says when the engine becomes outdated, or is not any more.
    pub fn run_outdated(&self, app: &AppHandle) {
        loop {
            std::thread::sleep(OUTDATED);
            let build = self.lock().build.clone();
            let outdated = build.is_some_and(|b| b.is_outdated());
            let changed = std::mem::replace(&mut self.lock().outdated, outdated) != outdated;
            if changed {
                app.emit("engine-outdated", outdated).ok();
            }
        }
    }
}

/// What the window sees of the status, and how many results are on screen.
#[tauri::command(async)]
pub fn watch_status(
    window: WebviewWindow,
    events: State<Events>,
    engine: State<Engine>,
    rows: Option<Rows>,
    on_status: To,
) {
    events.change(&engine, window.label(), |interest, _| {
        interest.status = Some((rows, on_status));
    });
}

/// Commands do not run in order: a window that watches again must not lose it to the end of the
/// watch before, so it says which channel it ends.
#[tauri::command(async)]
pub fn unwatch_status(window: WebviewWindow, events: State<Events>, engine: State<Engine>, channel: u32) {
    events.change(&engine, window.label(), |interest, _| {
        if interest.status.as_ref().is_some_and(|(_, to)| to.id() == channel) {
            interest.status = None;
        }
    });
}

/// Bytes of the target, one message when they differ. A failure comes as text.
#[tauri::command(async)]
pub fn watch_bytes(
    window: WebviewWindow,
    events: State<Events>,
    engine: State<Engine>,
    address: Address,
    length: usize,
    on_bytes: To,
) {
    events.change(&engine, window.label(), |interest, _| {
        interest.bytes = Some((Bytes { address, length }, on_bytes));
    });
}

#[tauri::command(async)]
pub fn unwatch_bytes(window: WebviewWindow, events: State<Events>, engine: State<Engine>, channel: u32) {
    events.change(&engine, window.label(), |interest, _| {
        if interest.bytes.as_ref().is_some_and(|(_, to)| to.id() == channel) {
            interest.bytes = None;
        }
    });
}

/// A request that only looks, made again at most every `every` milliseconds, and answered when
/// the answer differs. `name` is the window's own: the same name replaces the look.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments, reason = "what Tauri takes apart for us")]
pub fn watch_look(
    window: WebviewWindow,
    events: State<Events>,
    engine: State<Engine>,
    name: String,
    request: Request,
    every: u64,
    on_reply: To,
) {
    events.change(&engine, window.label(), |interest, keys| {
        *keys += 1;
        let watching = Watching { key: *keys, request, every, to: on_reply };
        interest.looks.insert(name, watching);
    });
}

#[tauri::command(async)]
pub fn unwatch_look(window: WebviewWindow, events: State<Events>, engine: State<Engine>, name: String, channel: u32) {
    events.change(&engine, window.label(), |interest, _| {
        if interest.looks.get(&name).is_some_and(|w| w.to.id() == channel) {
            interest.looks.remove(&name);
        }
    });
}

/// Whether a newer engine was built than the one that runs, as of the last look.
#[tauri::command]
pub fn engine_is_outdated(events: State<Events>) -> bool {
    events.lock().outdated
}
