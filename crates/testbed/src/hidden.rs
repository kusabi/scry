//! A thread that hides from debuggers, for the command `hide`.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Barrier};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::GetCurrentThread;

/// Written every millisecond by the thread of the command `hide`, which hides from debuggers.
pub static BY_HIDDEN_THREAD: AtomicU32 = AtomicU32::new(0);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtSetInformationThread(thread: HANDLE, class: u32, information: *mut u8, length: u32) -> i32;
}

/// Tells Windows not to report this thread to debuggers: a breakpoint in it goes to the program.
fn hide_from_debuggers() {
    const THREAD_HIDE_FROM_DEBUGGER: u32 = 0x11;
    // SAFETY: the pseudo handle of the current thread, and no information, as this class takes none.
    unsafe { NtSetInformationThread(GetCurrentThread(), THREAD_HIDE_FROM_DEBUGGER, std::ptr::null_mut(), 0) };
}

/// A thread that hides from debuggers writes `BY_HIDDEN_THREAD` from now on. Returns once it has
/// hidden.
pub fn start() {
    let hidden = Arc::new(Barrier::new(2));
    let done = hidden.clone();
    std::thread::spawn(move || {
        hide_from_debuggers();
        done.wait();
        loop {
            BY_HIDDEN_THREAD.fetch_add(1, Relaxed);
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    hidden.wait();
}
