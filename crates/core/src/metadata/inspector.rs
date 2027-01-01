//! `scry-inspector`: a process of its own, of the same bitness as the program, which asks the program's runtime. A
//! crash or a hang ends that process and nothing else. Any framework can use it.

use scry_inspector::{Answer, Request};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Opening it loads the runtime's reader, which may be checked for its signature first.
const OPENING: Duration = Duration::from_secs(20);
/// Other questions are answered in milliseconds. Whoever asks may hold up the whole session for this long, once.
const ANSWERING: Duration = Duration::from_secs(3);

/// Ends what is in it when it is closed, so also when the process that holds it dies.
struct Job(HANDLE);

// SAFETY: A handle may be used and closed by any thread.
unsafe impl Send for Job {}

impl Job {
    fn holding(child: &Child) -> Option<Job> {
        // SAFETY: A job without a name, with a limit of the size that is given, and a process that is open.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let job = Job(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&limits) as u32;
            let set =
                SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size);
            (set != 0 && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0).then_some(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: It is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

struct Running {
    child: Child,
    _job: Job,
    /// A thread each way, so that a process that hangs holds neither writing nor reading up for ever.
    questions: Sender<Vec<u8>>,
    replies: Receiver<String>,
}

impl Drop for Running {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
    }
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    /// Why it is gone, when it was not meant to.
    trouble: Option<String>,
}

pub struct Inspector {
    state: Mutex<State>,
    pid: u32,
}

/// Beside the program that runs. A test program lies some folders below it, which only a build for development looks for.
fn find(is_64: bool) -> Result<PathBuf, String> {
    let name = format!("scry-inspector-{}.exe", if is_64 { 64 } else { 32 });
    let here = std::env::current_exe().map_err(|e| e.to_string())?;
    let folders = if cfg!(debug_assertions) { 5 } else { 1 };
    let found = here.ancestors().skip(1).take(folders).map(|folder| folder.join(&name)).find(|path| path.is_file());
    found.ok_or_else(|| format!("{name} is not beside {}", here.display()))
}

impl Inspector {
    /// Starts one and has it open the program.
    pub fn start(is_64: bool, open: Request) -> Result<Inspector, String> {
        let path = find(is_64)?;
        let shown = path.display();
        let mut child = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("{shown} cannot be started: {e}"))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let job = Job::holding(&child);
        let (Some(mut input), Some(output), Some(job)) = (input, output, job) else {
            _ = child.kill();
            return Err(format!("{shown} cannot be started: {}", std::io::Error::last_os_error()));
        };
        let pid = child.id();
        let (questions, asked) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for question in asked {
                if input.write_all(&question).and_then(|()| input.flush()).is_err() {
                    return;
                }
            }
        });
        let (answered, replies) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { return };
                if answered.send(line).is_err() {
                    return;
                }
            }
        });
        let running = Running { child, _job: job, questions, replies };
        let inspector = Inspector { state: Mutex::new(State { running: Some(running), trouble: None }), pid };
        match inspector.ask_for(&open, OPENING) {
            Ok(Answer::Opened) => Ok(inspector),
            Ok(_) => Err("the inspector answered something else".into()),
            Err(e) => Err(e),
        }
    }

    /// The error is either what the inspector says, or why there is none any more.
    pub fn ask(&self, request: &Request) -> Result<Answer, String> {
        self.ask_for(request, ANSWERING)
    }

    fn ask_for(&self, request: &Request, limit: Duration) -> Result<Answer, String> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(running) = &state.running else {
            return Err(state.trouble.clone().unwrap_or_else(|| "the inspector was ended".into()));
        };
        let mut question = serde_json::to_vec(request).map_err(|e| e.to_string())?;
        question.push(b'\n');
        _ = running.questions.send(question);
        let what = match running.replies.recv_timeout(limit) {
            Ok(line) => match serde_json::from_str::<Result<Answer, String>>(&line) {
                Ok(reply) => return reply,
                Err(_) => "the inspector said something that is no answer".into(),
            },
            Err(RecvTimeoutError::Timeout) => {
                format!("the inspector did not answer in {} seconds and was ended", limit.as_secs())
            }
            Err(RecvTimeoutError::Disconnected) => "the inspector stopped unexpectedly".to_string(),
        };
        (state.running, state.trouble) = (None, Some(what.clone()));
        Err(what)
    }

    pub fn trouble(&self) -> Option<String> {
        // While a question is being answered there is no news.
        self.state.try_lock().ok().and_then(|state| state.trouble.clone())
    }

    /// Its process, while there is one.
    pub fn pid(&self) -> Option<u32> {
        let is_there = self.state.try_lock().map_or(true, |state| state.running.is_some());
        is_there.then_some(self.pid)
    }

    pub fn close(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).running = None;
    }
}
