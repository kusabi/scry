//! Holds all threads of a game for a moment, so that code can be changed that they may be in.

use crate::process::Process;
use std::mem::zeroed;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Threading::*;

/// Until it is dropped.
pub(crate) struct Held {
    threads: Vec<(u32, HANDLE)>,
    is_64: bool,
}

/// The processor wants it at a multiple of 16.
#[repr(align(16))]
struct Aligned(CONTEXT);

impl Held {
    fn all(process: &Process) -> Result<Held, String> {
        let mut held = Held { threads: Vec::new(), is_64: process.is_64 };
        // One that was not held yet may have started another meanwhile.
        for _ in 0..100 {
            let all = process.threads(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_SYNCHRONIZE);
            let before = held.threads.len();
            let mut problem = Ok(());
            for (id, thread) in all.map_err(|e| e.to_string())? {
                if problem.is_err() || held.threads.iter().any(|t| t.0 == id) {
                    unsafe { CloseHandle(thread) };
                } else {
                    problem = held.add(id, thread);
                }
            }
            problem?;
            if held.threads.len() == before {
                return Ok(held);
            }
        }
        Err("the game keeps starting threads".into())
    }

    fn add(&mut self, id: u32, thread: HANDLE) -> Result<(), String> {
        unsafe {
            if SuspendThread(thread) == u32::MAX {
                let has_ended = WaitForSingleObject(thread, 20) == WAIT_OBJECT_0;
                CloseHandle(thread);
                return if has_ended { Ok(()) } else { Err("a thread of the game cannot be held".into()) };
            }
        }
        self.threads.push((id, thread));
        Ok(())
    }

    /// Where each thread goes on. Asking also waits until it really stands still.
    fn places(&self) -> Result<Vec<u64>, String> {
        let place = |thread: HANDLE| unsafe {
            if self.is_64 {
                let mut c: Aligned = zeroed();
                c.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                (GetThreadContext(thread, &mut c.0) != 0).then_some(c.0.Rip)
            } else {
                let mut c: WOW64_CONTEXT = zeroed();
                c.ContextFlags = WOW64_CONTEXT_CONTROL;
                (Wow64GetThreadContext(thread, &mut c) != 0).then_some(c.Eip as u64)
            }
        };
        let mut out = Vec::new();
        for (_, thread) in &self.threads {
            match place(*thread) {
                Some(at) => out.push(at),
                None if unsafe { WaitForSingleObject(*thread, 0) } == WAIT_OBJECT_0 => {}
                None => return Err("Windows does not say where a thread of the game is".into()),
            }
        }
        Ok(out)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for (_, thread) in &self.threads {
            unsafe {
                ResumeThread(*thread);
                CloseHandle(*thread);
            }
        }
    }
}

/// Holds all threads while none of them is within one of these stretches of code. The first byte of each is not
/// part of it: who has yet to run that finds whatever is there by then.
pub(crate) fn hold_outside(process: &Process, stretches: &[(u64, u64)]) -> Result<Held, String> {
    for _ in 0..40 {
        let held = Held::all(process)?;
        let places = held.places()?;
        let is_in = |at: &u64| stretches.iter().any(|(start, end)| start < at && at < end);
        if !places.iter().any(is_in) {
            return Ok(held);
        }
        drop(held);
        std::thread::sleep(Duration::from_millis(5));
    }
    Err("a thread of the game stays inside that code, so it cannot be changed safely: try again".into())
}
