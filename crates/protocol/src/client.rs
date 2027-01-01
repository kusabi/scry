//! Starting the engine, and talking to it.

use crate::{Address, Event, Hello, Message, PROTOCOL, Reply, Request, Status, Want, build_of, pipe_name};
use serde::de::DeserializeOwned;
use std::fs::File;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::ERROR_PIPE_BUSY;
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::System::Threading::DETACHED_PROCESS;

/// How long an engine may take to start or end.
const PATIENCE: Duration = Duration::from_secs(10);

/// A connection to the engine. One request at a time.
pub struct Client {
    pipe: BufReader<File>,
    engine: PathBuf,
    pub hello: Hello,
}

impl Client {
    /// Connects to the engine of this user, and starts the one beside this program if none runs.
    pub fn connect() -> Result<Self> {
        let engine = std::env::current_exe()?.with_file_name("scry-engine.exe");
        Client::connect_with(&pipe_name(), &engine)
    }

    pub fn connect_with(name: &str, engine: &Path) -> Result<Self> {
        let deadline = Instant::now() + PATIENCE;
        let mut started = false;
        loop {
            if let Some(file) = open(name)? {
                let mut client = Client { pipe: BufReader::new(file), engine: engine.into(), hello: Hello::default() };
                // An engine that is just ending may hang up.
                if let Ok(Ok(hello)) = client.call(&Message::Hello) {
                    client.hello = hello;
                    if client.hello.protocol == PROTOCOL {
                        return Ok(client);
                    }
                    if started {
                        return Err(Error::other(
                            "scry-engine.exe is of another version than this program: build both",
                        ));
                    }
                    // Of another version, and nothing here can talk to it.
                    client.call::<()>(&Message::Stop).ok();
                }
            } else if !started {
                start(engine)?;
                started = true;
            }
            if Instant::now() > deadline {
                return Err(Error::new(ErrorKind::TimedOut, "the engine does not answer"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The outer result is about the connection: after an error there, connect again.
    pub fn request(&mut self, request: Request) -> Result<std::result::Result<Reply, String>> {
        self.call(&Message::Do(request))
    }

    /// Memory of the target: see `Message::Read` for what comes back.
    pub fn read_memory(&mut self, address: Address, length: usize) -> Result<std::result::Result<Vec<u8>, String>> {
        match self.call::<usize>(&Message::Read { address, length })? {
            Ok(size) => {
                let mut bytes = vec![0; size];
                self.pipe.read_exact(&mut bytes)?;
                Ok(Ok(bytes))
            }
            Err(e) => Ok(Err(e)),
        }
    }

    /// Ends the engine, unless others use it.
    pub fn leave(mut self) {
        self.call::<()>(&Message::Leave).ok();
    }

    /// Ends the engine, and with it the session of every client.
    pub fn stop(mut self) {
        self.call::<()>(&Message::Stop).ok();
    }

    /// Ends the engine that listens there, if one does. Even one of another version.
    pub fn stop_running(name: &str) -> Result<()> {
        if let Some(file) = open(name)? {
            let client = Client { pipe: BufReader::new(file), engine: PathBuf::new(), hello: Hello::default() };
            client.stop();
        }
        Ok(())
    }

    /// Whether the engine was built again since it started.
    pub fn is_outdated(&self) -> bool {
        self.build().is_outdated()
    }

    fn build(&self) -> Build {
        Build { engine: self.engine.clone(), running: self.hello.build }
    }

    /// Turns the connection into a stream of what changed, see `watch.rs`. It says
    /// nothing until it is told what is wanted.
    /// What it is told comes by `Events`; what it watches is set with `want` of another connection
    /// to the same engine, by the number that comes with it.
    pub fn watch(mut self) -> Result<(Events, u64, Build)> {
        let stream = self.call::<u64>(&Message::Watch)?.map_err(Error::other)?;
        let build = self.build();
        Ok((Events(self.pipe), stream, build))
    }

    /// Replaces what a stream watches. What is wanted now is sent at once, and then as it changes.
    pub fn want(&mut self, stream: u64, want: &Want) -> Result<std::result::Result<(), String>> {
        let want = want.clone();
        self.call(&Message::Want { stream, want })
    }

    fn call<T: DeserializeOwned>(&mut self, message: &Message) -> Result<std::result::Result<T, String>> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.pipe.get_mut().write_all(&line)?;
        let mut answer = String::new();
        if self.pipe.read_line(&mut answer)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(serde_json::from_str(&answer)?)
    }
}

/// What came over a stream.
#[derive(Debug)]
pub enum Pushed {
    Status(Box<Status>),
    Look {
        key: u32,
        reply: Box<std::result::Result<Reply, String>>,
    },
    /// The memory, then as many bytes that are 1 where it could be read: see `Message::Read`.
    Bytes(Vec<u8>),
    BytesFailed(String),
}

/// The reading end of a stream.
pub struct Events(BufReader<File>);

impl Events {
    /// Waits for the next one. An error means the connection is gone.
    pub fn wait(&mut self) -> Result<Pushed> {
        let mut line = String::new();
        if self.0.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(match serde_json::from_str(&line)? {
            Event::Status(status) => Pushed::Status(status),
            Event::Look { key, reply } => Pushed::Look { key, reply },
            Event::Bytes(size) => {
                let mut bytes = vec![0; size];
                self.0.read_exact(&mut bytes)?;
                Pushed::Bytes(bytes)
            }
            Event::BytesFailed(problem) => Pushed::BytesFailed(problem),
        })
    }
}

/// Whether the engine was built again since it started, apart from the connection.
#[derive(Clone, Debug)]
pub struct Build {
    engine: PathBuf,
    running: u64,
}

impl Build {
    pub fn is_outdated(&self) -> bool {
        let build = build_of(&self.engine);
        build != 0 && build != self.running
    }
}

/// None if no engine listens there.
fn open(name: &str) -> Result<Option<File>> {
    let mut options = File::options();
    // Whoever listens may see who we are, but not act as us.
    options.read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION.0);
    let deadline = Instant::now() + PATIENCE;
    loop {
        match options.open(name) {
            Ok(file) => return Ok(Some(file)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            // Between two clients, for a moment.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
}

fn start(engine: &Path) -> Result<()> {
    if !engine.exists() {
        let problem = format!("{} is missing: run cargo build", engine.display());
        return Err(Error::new(ErrorKind::NotFound, problem));
    }
    let program = if cfg!(debug_assertions) { copy_of(engine)? } else { engine.into() };
    Command::new(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Ctrl+C in the terminal of a client is not for the engine.
        .creation_flags(DETACHED_PROCESS.0)
        .spawn()?;
    Ok(())
}

/// Windows locks a program that runs, so a build would fail. In development a copy runs instead.
fn copy_of(engine: &Path) -> Result<PathBuf> {
    let folder = engine.with_file_name("running");
    std::fs::create_dir_all(&folder)?;
    let copy = folder.join(format!("scry-engine-{}.exe", build_of(engine)));
    // Those of earlier builds, except any that still run.
    for old in std::fs::read_dir(&folder)?.flatten() {
        if old.path() != copy {
            std::fs::remove_file(old.path()).ok();
        }
    }
    if !copy.exists() {
        std::fs::copy(engine, &copy)?;
    }
    Ok(copy)
}
