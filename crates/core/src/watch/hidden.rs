//! Threads that the game hides from debuggers (`ThreadHideFromDebugger`). Windows gives their reports to the game
//! instead of to us, and it would end on the first one. It cannot be undone from outside, so nothing of ours may
//! ever reach them: no watched places, no breakpoints in the code, no steps.

use super::*;
use windows_sys::Wdk::System::Threading::{NtQueryInformationThread, ThreadHideFromDebugger};
use windows_sys::Win32::System::Threading::THREAD_QUERY_INFORMATION;

/// A new thread hides itself, so where others hide it is left alone for this long.
const YOUNG: Duration = Duration::from_millis(500);
const LOOKS: Duration = Duration::from_millis(20);
pub(super) const IN_CODE: &str = "this game hides threads from debuggers and would end on a breakpoint in its code: only the processor's places work";

pub(super) fn is_hidden(thread: HANDLE) -> bool {
    let mut hidden = 0u8;
    let status =
        unsafe { NtQueryInformationThread(thread, ThreadHideFromDebugger, (&raw mut hidden).cast(), 1, &mut 0) };
    status == 0 && hidden != 0
}

/// How many threads of a game hide, and how many it has.
pub(super) fn count(process: &Process) -> (usize, usize) {
    let all = process.threads(THREAD_QUERY_INFORMATION).unwrap_or_default();
    let hides = |(_, thread): &&(u32, HANDLE)| {
        let hides = is_hidden(*thread);
        unsafe { CloseHandle(*thread) };
        hides
    };
    (all.iter().filter(hides).count(), all.len())
}

impl Debugger<'_> {
    /// Before anything is set in a thread that was not there yet.
    pub(super) fn meet(&mut self, id: u32, thread: HANDLE) {
        if is_hidden(thread) {
            self.hidden.insert(id, None);
            self.shared.hides.store(true, Relaxed);
        } else if self.shared.hides.load(Relaxed) {
            self.hidden.insert(id, Some(Instant::now()));
        }
    }

    /// Finds threads that hide by now, and those that turned out not to.
    pub(super) fn look_for_hidden(&mut self) {
        if self.looked.is_some_and(|at| at.elapsed() < LOOKS) {
            return;
        }
        self.looked = Some(Instant::now());
        let mut changed = Vec::new();
        for (id, thread) in &self.threads {
            let known = self.hidden.get(id).copied();
            if known == Some(None) {
                continue;
            }
            if is_hidden(*thread as HANDLE) {
                self.hidden.insert(*id, None);
                self.shared.hides.store(true, Relaxed);
                changed.push(*id);
            } else if known.flatten().is_some_and(|since| since.elapsed() > YOUNG) {
                self.hidden.remove(id);
                changed.push(*id);
            }
        }
        for id in changed {
            let Some(thread) = self.threads.get(&id).map(|t| *t as HANDLE) else { continue };
            unsafe {
                if SuspendThread(thread) != u32::MAX {
                    self.arm(thread, id, None);
                    ResumeThread(thread);
                }
            }
        }
        if self.shared.hides.load(Relaxed) {
            self.clear_code();
        }
    }

    /// Any thread may come by a breakpoint in the code, also one that hides.
    fn clear_code(&mut self) {
        let mut wanted = locked(&self.shared.wanted);
        let before = wanted.len();
        wanted.retain(|w| {
            if w.is_in_code() {
                w.running.store(false, Relaxed);
            }
            !w.is_in_code()
        });
        if wanted.len() != before {
            self.shared.revision.fetch_add(1, Relaxed);
            *locked(&self.shared.problem) = Some(IN_CODE.into());
        }
    }
}
