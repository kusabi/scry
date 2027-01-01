//! Answers the requests of clients from a [`scry_session::Session`]. What a request means for the program, the table
//! and the debugger is decided there: here it is only put into the protocol's words, and back.

mod classes;
mod code;
mod convert;
mod files;
mod follow;
mod functions;
mod hints;
mod objects;
mod options;
mod registers;
mod rows;
mod scans;
mod scripts;
mod search;
mod stopping;
mod table;
mod tracing;
mod watching;
mod ways;

pub use files::data_folder;
pub use watching::push;

use files::Files;
use scry_core::process::Process;
use scry_core::{Memory, process::list};
use scry_protocol::{Address, MOST_BYTES, ModuleRow, ProcessInfo, RegionRow, Reply, Request};
use scry_session::{Action, Session};
use search::Search;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Most rows that one request gives.
const PAGE: usize = 1000;
/// How long a cheat may take to turn itself off before the program is left.
const TURNING_OFF: Duration = Duration::from_secs(10);

pub struct Engine {
    /// Locked before `session` where both are needed.
    own: Mutex<Own>,
    session: Arc<Mutex<Session>>,
}

/// What clients see that the session does not know.
struct Own {
    files: Files,
    search: Option<Search>,
    /// How many searches there were.
    searches: u64,
    scans: scans::Look,
    /// Threads that hide from debuggers, and when they were counted for which program.
    hidden: Option<(u32, Instant, bool)>,
    options: options::Options,
    /// What a pointer scan is for: what is added from it is like this.
    pointer_like: Option<scry_session::EntryChange>,
    places: objects::Places,
    /// Decided about what is unsaved: nothing more is kept of it.
    is_ending: bool,
    /// The function whose callers were searched last, and when that was known for the process.
    callers_of: Option<(u64, u64)>,
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn process(session: &Session) -> Result<Arc<Process>, String> {
    session.process.clone().ok_or_else(|| "attach to a program first".into())
}

/// As a sentence: the session's words are also used inside others.
fn sentence(text: String) -> String {
    let mut letters = text.chars();
    match letters.next() {
        // Not the name of a file or a cheat.
        Some(first) if text.split([' ', ':']).next().is_some_and(|w| w.chars().all(|c| c.is_ascii_lowercase())) => {
            first.to_uppercase().chain(letters).collect()
        }
        _ => text,
    }
}

impl Engine {
    pub fn start() -> Arc<Self> {
        Engine::start_in(data_folder())
    }

    /// Keeps what outlasts it in `data`, if anywhere.
    pub fn start_in(data: Option<PathBuf>) -> Arc<Self> {
        let session = Session::start();
        let mut options = options::Options::load(data.as_ref());
        {
            let mut locked = locked(&session);
            if let Err(e) = options.apply(&session, &mut locked) {
                locked.warn(e);
            }
            if let Some(data) = &data {
                locked.start_recovery(data.join("recovery"));
            }
        }
        let own = Own {
            files: Files::new(data),
            search: None,
            searches: 0,
            scans: Default::default(),
            hidden: None,
            options,
            pointer_like: None,
            places: Default::default(),
            is_ending: false,
            callers_of: None,
        };
        let engine = Arc::new(Engine { own: Mutex::new(own), session });
        let weak = Arc::downgrade(&engine);
        std::thread::spawn(move || {
            while let Some(engine) = weak.upgrade() {
                engine.keep();
                drop(engine);
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        engine
    }

    /// What has to outlast this program, should it end without warning.
    fn keep(&self) {
        let mut own = self.own();
        if own.is_ending {
            return;
        }
        let mut session = self.session();
        session.keep_recovery(false, |_| String::new());
        own.options.keep_seen(&session);
    }

    fn own(&self) -> MutexGuard<'_, Own> {
        locked(&self.own)
    }

    fn session(&self) -> MutexGuard<'_, Session> {
        locked(&self.session)
    }

    /// What went wrong comes as text for the user.
    pub fn handle(self: &Arc<Self>, request: Request) -> Result<Reply, String> {
        self.answer(request).map_err(sentence)
    }

    /// The bytes and then the flags of `Message::Read`.
    pub fn read_memory(&self, address: Address, length: usize) -> Result<Vec<u8>, String> {
        let process = process(&self.session()).map_err(sentence)?;
        let mut bytes = vec![0; length.min(MOST_BYTES)];
        let mut readable = vec![1; bytes.len()];
        for failed in process.read_parts(address.0, &mut bytes) {
            readable[failed].fill(0);
        }
        bytes.extend(readable);
        Ok(bytes)
    }

    fn answer(self: &Arc<Self>, request: Request) -> Result<Reply, String> {
        use Request as R;
        match request {
            R::Processes => {
                let all = list().map_err(|e| format!("cannot list the programs: {e}"))?;
                let row = |p: scry_core::process::ProcessInfo| ProcessInfo {
                    pid: p.pid,
                    name: p.name,
                    window: p.window.unwrap_or_default(),
                };
                Ok(Reply::Processes(all.into_iter().map(row).collect()))
            }
            R::Status { rows } => Ok(Reply::Status(self.status(rows))),
            R::Messages => Ok(Reply::Messages(rows::messages(&self.session(), usize::MAX))),
            R::Attach { pid } => self.attach(pid),
            R::Detach { keep_patches } => self.leave(keep_patches),
            R::Modules => {
                let session = self.session();
                let process = process(&session)?;
                let row = |m: &scry_core::process::Module| ModuleRow {
                    name: m.name.clone(),
                    base: Address(m.base),
                    size: m.size,
                    code: Address(process.code_start(m)),
                };
                Ok(Reply::Modules(session.modules.iter().map(row).collect()))
            }
            R::Region { address } => self.region(address),
            R::Resolve { address } => Ok(Reply::Resolve(Address(self.session().eval(&address)?))),

            request @ (R::Scan { .. }
            | R::CancelScan
            | R::UndoScan
            | R::SaveScan
            | R::NewScan
            | R::Results(_)
            | R::AddResults { .. }
            | R::WriteResults { .. }
            | R::RemoveResults { .. }) => self.scan_request(request),

            request @ (R::NewTable { .. } | R::OpenTable { .. } | R::SaveTable { .. }) => self.file_request(request),

            request @ (R::AddAddress { .. }
            | R::AddAddresses { .. }
            | R::AddRange { .. }
            | R::FollowPath { .. }
            | R::EditEntry { .. }
            | R::EditEntries { .. }
            | R::SetValues { .. }
            | R::SetFrozen { .. }
            | R::RemoveEntries { .. }
            | R::AddGroup { .. }
            | R::MoveEntries { .. }
            | R::EditGroup { .. }
            | R::UndoTable
            | R::RedoTable
            | R::CopyEntries { .. }
            | R::PasteEntries { .. }) => self.table_request(request),

            request @ (R::FindCode { .. } | R::CancelFindCode | R::CodeResults(_)) => self.search_request(request),

            request @ (R::Disassemble { .. }
            | R::SetComment { .. }
            | R::Write { .. }
            | R::UndoWrite
            | R::Assemble { .. }
            | R::Patch { .. }
            | R::Restore { .. }) => self.code_request(request),

            request
            @ (R::AddScript { .. } | R::Text { .. } | R::Script(_) | R::ScriptCheck | R::Console | R::Study) => {
                self.script_request(request)
            }

            request @ (R::Pointer(_) | R::Pointers(_)) => self.pointer_request(request),

            request @ (R::Object(_) | R::Known | R::Suggested | R::LookAt { .. } | R::Follow(_) | R::FindValue(_)) => {
                self.object_request(request)
            }

            request @ (R::Functions | R::Connections { .. }) => self.function_request(request),

            request @ (R::Class(_) | R::Classes { .. } | R::ClassDetails { .. } | R::ClassUsers { .. }) => {
                self.class_request(request)
            }

            request @ (R::Trace(_) | R::TraceRows { .. } | R::TraceRegisters { .. } | R::FindInTrace { .. }) => {
                self.trace_request(request)
            }

            request @ (R::SetSpeed { .. }
            | R::Option(_)
            | R::Options
            | R::Choices { .. }
            | R::Hotkeys { .. }
            | R::SetPlace { .. }
            | R::CompareCode { .. }
            | R::ChangedCode
            | R::Recover { .. }
            | R::RecoverLater) => self.option_request(request),

            request => self.stop_request(request),
        }
    }

    fn attach(&self, pid: u32) -> Result<Reply, String> {
        self.leave(false)?;
        let mut own = self.own();
        let mut session = self.session();
        session.apply(Action::Attach(pid))?;
        own.search = None;
        own.hidden = None;
        let name = session.process.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        own.files.look_for_offers(pid, &name);
        drop((own, session));
        // The client shows them right away. A folder on a slow drive is not waited for.
        let start = Instant::now();
        while !self.own().files.has_looked() && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(Reply::Done)
    }

    /// Detaches. Unless `keep`, all that Scry changed in the program is put back first, and it stays attached when
    /// something of that fails. Frozen values are just let go.
    fn leave(&self, keep: bool) -> Result<Reply, String> {
        if !keep {
            self.reverse()?;
        }
        let mut own = self.own();
        let mut session = self.session();
        if session.process.is_some() {
            session.apply(Action::KeepCode)?;
            session.apply(Action::Detach)?;
        }
        own.search = None;
        Ok(Reply::Done)
    }

    /// Turns the scripts off that are on, and puts code back.
    fn reverse(&self) -> Result<(), String> {
        let start = Instant::now();
        {
            let mut session = self.session();
            let on: Vec<_> = session.would_lose(&Action::Detach).into_iter().map(|(entry, _)| entry).collect();
            if !on.is_empty() {
                session.apply(Action::TurnOff(on))?;
            }
        }
        loop {
            let mut session = self.session();
            let left = session.would_lose(&Action::Detach);
            let Some((_, name)) = left.last() else {
                let is_alive = session.process.as_ref().is_some_and(|p| p.is_alive());
                return if is_alive { session.apply(Action::RestoreCode) } else { Ok(()) };
            };
            if !session.is_turning() {
                let why = session.turn_error.clone().unwrap_or_else(|| "nobody knows why".into());
                return Err(format!("{name} could not be turned off, so Scry is still attached: {why}"));
            }
            if start.elapsed() > TURNING_OFF {
                return Err(format!("{name} takes too long to turn off, so Scry is still attached"));
            }
            drop(session);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn region(&self, address: Address) -> Result<Reply, String> {
        let (process, modules) = {
            let session = self.session();
            (process(&session)?, session.modules.clone())
        };
        let Some(pages) = process.pages(address.0) else { return Ok(Reply::Region(None)) };
        let module = scry_core::address::module_at(address.0, &modules).map(|m| m.name.clone());
        Ok(Reply::Region(Some(RegionRow {
            protection: pages.protection,
            allocation_base: Address(pages.allocation),
            base: Address(pages.base),
            size: pages.size,
            module,
        })))
    }

    /// The last client went away: a program that it stopped must not stand for ever.
    pub fn no_clients(&self) {
        let _ = self.session().apply(Action::Continue);
    }

    /// Before this program ends: nothing of Scry may stay in the other one that could be taken back. `is_asked`: the
    /// user has decided about changes to the table that are not saved. Else they are offered the next time.
    pub fn close(&self, is_asked: bool) {
        if is_asked {
            self.own().is_ending = true;
            self.session().drop_recovery();
        }
        // What cannot be taken back stays: that is safer than forcing it.
        let _ = self.reverse();
        let mut session = self.session();
        let _ = session.apply(Action::LetGo);
        let _ = session.apply(Action::Detach);
    }
}
