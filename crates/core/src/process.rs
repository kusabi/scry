use crate::Memory;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io::{Error, Result};
use std::mem::{size_of, zeroed};
use std::sync::{PoisonError, RwLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtGetNextThread(
        process: HANDLE,
        thread: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> i32;
}

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Title of its main window, if it has one.
    pub window: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub path: String,
    pub base: u64,
    pub size: u64,
}

impl Module {
    /// Comes with Windows, so it is hardly ever what one looks for.
    pub fn is_system(&self) -> bool {
        self.path.to_lowercase().contains(r":\windows\")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub base: u64,
    pub size: u64,
    pub writable: bool,
    pub executable: bool,
    /// Memory shared through a file or section, as emulators use.
    pub mapped: bool,
}

/// The memory around an address: the pages from its own on that are alike.
pub struct Pages {
    /// Where what was asked for in one piece starts.
    pub allocation: u64,
    pub base: u64,
    pub size: u64,
    /// Like `Execute/Read`, `Read/Write` or `Free`.
    pub protection: String,
}

fn protection(info: &MEMORY_BASIC_INFORMATION) -> String {
    match info.State {
        MEM_FREE => return "Free".into(),
        MEM_RESERVE => return "Reserved".into(),
        _ => {}
    }
    let name = match info.Protect & 0xff {
        PAGE_READONLY => "Read",
        PAGE_READWRITE => "Read/Write",
        PAGE_WRITECOPY => "Read/Copy on write",
        PAGE_EXECUTE => "Execute",
        PAGE_EXECUTE_READ => "Execute/Read",
        PAGE_EXECUTE_READWRITE => "Execute/Read/Write",
        PAGE_EXECUTE_WRITECOPY => "Execute/Copy on write",
        _ => "No access",
    };
    let guard = if info.Protect & PAGE_GUARD != 0 { " (guard)" } else { "" };
    format!("{name}{guard}")
}

/// The instruction that reports to a debugger.
const INT3: u8 = 0xcc;

struct Plant {
    /// What belongs there.
    byte: u8,
    /// Not in the code right now, as something else was written over it: from where on, and what was there.
    aside: Option<(u64, Vec<u8>)>,
}

/// An open process. The handle keeps the process id from being reused.
pub struct Process {
    handle: isize,
    pub pid: u32,
    pub name: String,
    pub is_64: bool,
    /// Breakpoints in the code.
    planted: RwLock<BTreeMap<u64, Plant>>,
}

/// The version that a program or library file names: four numbers of 16 bits, the first one highest.
pub fn file_version(path: &str) -> Option<u64> {
    let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the path ends in a zero, the buffer is as large as asked for, and what is found lies inside it.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let root = [u16::from(b'\\'), 0];
        let (mut found, mut length) = (std::ptr::null_mut(), 0u32);
        if VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut found, &mut length) == 0
            || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = std::ptr::read_unaligned(found.cast::<VS_FIXEDFILEINFO>());
        Some(u64::from(info.dwFileVersionMS) << 32 | u64::from(info.dwFileVersionLS))
    }
}

struct Snapshot(HANDLE);

impl Drop for Snapshot {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn snapshot(flags: u32, pid: u32) -> Result<Snapshot> {
    for _ in 0..20 {
        let handle = unsafe { CreateToolhelp32Snapshot(flags, pid) };
        if handle != INVALID_HANDLE_VALUE {
            return Ok(Snapshot(handle));
        }
        // Documented: retry while the process is loading or unloading modules.
        let error = Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_BAD_LENGTH as i32) {
            return Err(error);
        }
    }
    Err(Error::other("the module list keeps changing"))
}

fn wide(text: &[u16]) -> String {
    String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0).unwrap_or(text.len())])
}

/// Every running process, those with a window first.
pub fn list() -> Result<Vec<ProcessInfo>> {
    let mut windows = Vec::<(u32, String)>::new();
    unsafe extern "system" fn each(window: HWND, out: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(window) != 0 && GetWindow(window, GW_OWNER).is_null() {
                let mut title = [0u16; 256];
                // Not `GetWindowTextW`: for a window of our own that waits for its thread.
                let len = InternalGetWindowText(window, title.as_mut_ptr(), title.len() as i32);
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                if len > 0 {
                    (*(out as *mut Vec<(u32, String)>)).push((pid, wide(&title)));
                }
            }
        }
        1
    }
    unsafe { EnumWindows(Some(each), &raw mut windows as LPARAM) };

    let snap = snapshot(TH32CS_SNAPPROCESS, 0)?;
    let mut out = Vec::new();
    unsafe {
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap.0, &mut entry);
        while more != 0 {
            let pid = entry.th32ProcessID;
            let window = windows.iter().find(|w| w.0 == pid).map(|w| w.1.clone());
            out.push(ProcessInfo { pid, name: wide(&entry.szExeFile), window });
            more = Process32NextW(snap.0, &mut entry);
        }
    }
    out.retain(|p| p.pid != 0);
    out.sort_by_key(|p| (p.window.is_none(), p.name.to_lowercase()));
    Ok(out)
}

impl Process {
    pub fn open(pid: u32) -> Result<Self> {
        const ACCESS: u32 = PROCESS_VM_READ
            | PROCESS_VM_WRITE
            | PROCESS_VM_OPERATION
            | PROCESS_QUERY_INFORMATION
            | PROCESS_CREATE_THREAD;
        unsafe {
            let handle = OpenProcess(ACCESS | PROCESS_SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                return Err(Error::last_os_error());
            }
            let mut process =
                Process { handle: handle as isize, pid, name: String::new(), is_64: true, planted: RwLock::default() };
            let mut wow = 0;
            if IsWow64Process(handle, &mut wow) == 0 {
                return Err(Error::last_os_error());
            }
            process.is_64 = wow == 0;
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len) == 0 {
                return Err(Error::last_os_error());
            }
            let path = wide(&path[..len as usize]);
            process.name = path.rsplit('\\').next().unwrap_or(&path).into();
            Ok(process)
        }
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.handle as HANDLE
    }

    /// What it ended with, if it has. An exception that nobody took is in there.
    pub fn exit_code(&self) -> Option<u32> {
        let mut code = 0;
        (!self.is_alive() && unsafe { GetExitCodeProcess(self.raw(), &mut code) } != 0).then_some(code)
    }

    pub fn is_alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_TIMEOUT }
    }

    pub fn pointer_size(&self) -> usize {
        if self.is_64 { 8 } else { 4 }
    }

    /// The threads that run, each with a handle that has these rights and is to be closed. Much faster than Windows'
    /// own list, which is of all programs: that takes 0.2 s.
    pub(crate) fn threads(&self, rights: u32) -> Result<Vec<(u32, HANDLE)>> {
        const STILL_RUNS: u32 = 259;
        let (mut all, mut before): (Vec<HANDLE>, HANDLE) = (Vec::new(), std::ptr::null_mut());
        let rights = rights | THREAD_QUERY_INFORMATION;
        let end = loop {
            let mut next: HANDLE = std::ptr::null_mut();
            let status = unsafe { NtGetNextThread(self.raw(), before, rights, 0, 0, &mut next) };
            if status < 0 {
                break status;
            }
            before = next;
            all.push(next);
        };
        let mut out = Vec::new();
        for thread in all {
            let mut code = 0;
            let runs = unsafe { GetExitCodeThread(thread, &mut code) } != 0 && code == STILL_RUNS;
            if runs && end == STATUS_NO_MORE_ENTRIES {
                out.push((unsafe { GetThreadId(thread) }, thread));
            } else {
                unsafe { CloseHandle(thread) };
            }
        }
        match end {
            STATUS_NO_MORE_ENTRIES => Ok(out),
            _ => Err(Error::other(format!("Windows does not say which threads the game has: {end:X}"))),
        }
    }

    /// The program itself comes first.
    pub fn modules(&self) -> Result<Vec<Module>> {
        let snap = snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, self.pid)?;
        let mut out = Vec::new();
        unsafe {
            let mut entry: MODULEENTRY32W = zeroed();
            entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
            let mut more = Module32FirstW(snap.0, &mut entry);
            while more != 0 {
                out.push(Module {
                    name: wide(&entry.szModule),
                    path: wide(&entry.szExePath),
                    base: entry.modBaseAddr as u64,
                    size: entry.modBaseSize as u64,
                });
                more = Module32NextW(snap.0, &mut entry);
            }
        }
        Ok(out)
    }

    /// All readable memory.
    pub fn regions(&self) -> Vec<Region> {
        let mut out = Vec::new();
        let mut at = 0u64;
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = zeroed();
            while VirtualQueryEx(self.raw(), at as *const c_void, &mut info, size_of_val(&info)) != 0 {
                let base = info.BaseAddress as u64;
                let size = info.RegionSize as u64;
                if info.State == MEM_COMMIT && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0 {
                    const WRITE: u32 =
                        PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
                    const EXECUTE: u32 =
                        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
                    out.push(Region {
                        base,
                        size,
                        writable: info.Protect & WRITE != 0,
                        executable: info.Protect & EXECUTE != 0,
                        mapped: info.Type == MEM_MAPPED,
                    });
                }
                match base.checked_add(size) {
                    Some(next) if next > at => at = next,
                    _ => break,
                }
            }
        }
        out
    }

    /// The pages that an address is in. None for one that no program can have.
    pub fn pages(&self, address: u64) -> Option<Pages> {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
        let len = unsafe { VirtualQueryEx(self.raw(), address as *const c_void, &mut info, size_of_val(&info)) };
        (len != 0).then(|| Pages {
            allocation: info.AllocationBase as u64,
            base: info.BaseAddress as u64,
            size: info.RegionSize as u64,
            protection: protection(&info),
        })
    }

    /// Whether the memory at a place can be run.
    pub fn is_code(&self, address: u64) -> bool {
        const EXECUTE: u32 = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = zeroed();
            let len = VirtualQueryEx(self.raw(), address as *const c_void, &mut info, size_of_val(&info));
            len != 0 && info.State == MEM_COMMIT && info.Protect & EXECUTE != 0
        }
    }

    /// Where the code of a module starts. That differs: programs made with .NET leave a gap after their header.
    /// Where the module itself starts, if none of it can be run.
    pub fn code_start(&self, module: &Module) -> u64 {
        let mut at = module.base;
        while at < module.base.saturating_add(module.size) {
            if self.is_code(at) {
                return at;
            }
            match self.pages(at).and_then(|pages| pages.base.checked_add(pages.size)) {
                Some(next) if next > at => at = next,
                _ => break,
            }
        }
        module.base
    }

    /// Whether a place is plain data: memory that can be written and not run. And where the memory starts that was
    /// asked for in one piece with it.
    pub fn kind_of(&self, address: u64) -> Option<(bool, u64)> {
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = zeroed();
            let len = VirtualQueryEx(self.raw(), address as *const c_void, &mut info, size_of_val(&info));
            let is_data = info.Protect & (PAGE_READWRITE | PAGE_WRITECOPY) != 0;
            (len != 0 && info.State == MEM_COMMIT).then_some((is_data, info.AllocationBase as u64))
        }
    }

    /// Also writes to read-only memory such as code, and puts its protection back.
    /// A breakpoint in the code stays when an instruction still starts there, for all one can see. Else it would
    /// end up in the middle of another one, such as the jump of a script: it steps aside until the old bytes are
    /// written back.
    pub fn write(&self, address: u64, bytes: &[u8]) -> Result<()> {
        let mut planted = self.planted.write().unwrap_or_else(PoisonError::into_inner);
        let end = address.saturating_add(bytes.len() as u64);
        if planted.range(address..end).next().is_none() {
            return self.write_through(address, bytes);
        }
        let mut old = vec![0; bytes.len()];
        if !self.read_through(address, &mut old) {
            return self.write_through(address, bytes);
        }
        for (at, plant) in planted.range(address..end).filter(|(_, plant)| plant.aside.is_none()) {
            let there = &mut old[(at - address) as usize];
            if *there == INT3 {
                *there = plant.byte;
            }
        }
        let mut real = bytes.to_vec();
        let mut new = Vec::new();
        for (at, plant) in planted.range_mut(address..end) {
            let i = (at - address) as usize;
            let aside = match &plant.aside {
                // Seen from where that write began, all is as it was.
                Some((from, before)) => {
                    let same = |(n, byte): (usize, &u8)| {
                        let k = (from + n as u64).checked_sub(address).map(|k| k as usize);
                        k.and_then(|k| bytes.get(k)).is_some_and(|b| b == byte)
                    };
                    if before.iter().enumerate().all(same) { None } else { plant.aside.clone() }
                }
                None if i == 0 || old[..=i] == bytes[..=i] => None,
                None => Some((address, old[..=i].to_vec())),
            };
            if aside.is_none() {
                real[i] = INT3;
            }
            new.push((plant, Plant { byte: bytes[i], aside }));
        }
        self.write_through(address, &real)?;
        new.into_iter().for_each(|(plant, new)| *plant = new);
        Ok(())
    }

    /// Sets the bits of `mask` to those of `bits`, and leaves the others as the game has them. It may change them at any
    /// time and nothing outside it can do this in one go: so they are read just before, and only bytes that would change
    /// are written.
    pub fn write_bits(&self, address: u64, mask: &[u8], bits: &[u8]) -> Result<()> {
        let now = self.read_vec(address, mask.len()).ok_or_else(|| Error::other("the memory cannot be read"))?;
        let new: Vec<u8> = now.iter().zip(mask).zip(bits).map(|((old, m), b)| old & !m | b & m).collect();
        let differs = |i: &usize| new[*i] != now[*i];
        match ((0..new.len()).find(differs), (0..new.len()).rev().find(differs)) {
            (Some(first), Some(last)) => self.write(address + first as u64, &new[first..=last]),
            _ => Ok(()),
        }
    }

    /// [`Process::write`] over code that the game may be running: its threads stand still meanwhile, and none of them in
    /// the middle of it.
    pub fn write_code(&self, address: u64, bytes: &[u8]) -> Result<()> {
        // We cannot hold ourselves. Only tests attach to their own process.
        let is_other = self.pid != std::process::id();
        let inside = (address, address.saturating_add(bytes.len() as u64));
        let _held = is_other.then(|| crate::hold::hold_outside(self, &[inside]));
        let _held = _held.transpose().map_err(Error::other)?;
        self.write(address, bytes)
    }

    /// Puts a breakpoint in the code.
    pub(crate) fn plant(&self, address: u64) -> bool {
        let mut planted = self.planted.write().unwrap_or_else(PoisonError::into_inner);
        if planted.contains_key(&address) {
            return true;
        }
        let mut old = [0];
        let done = self.read_through(address, &mut old) && self.write_through(address, &[INT3]).is_ok();
        if done {
            planted.insert(address, Plant { byte: old[0], aside: None });
        }
        done
    }

    /// Takes a breakpoint out of the code. Whatever the game itself has put there since stays.
    pub(crate) fn uproot(&self, address: u64) {
        let mut planted = self.planted.write().unwrap_or_else(PoisonError::into_inner);
        let mut now = [0];
        if let Some(Plant { byte, aside: None }) = planted.remove(&address)
            && self.read_through(address, &mut now)
            && now[0] == INT3
        {
            let _ = self.write_through(address, &[byte]);
        }
    }

    fn write_through(&self, address: u64, bytes: &[u8]) -> Result<()> {
        if self.write_plain(address, bytes) {
            return Ok(());
        }
        unsafe {
            let at = address as *const c_void;
            let mut info: MEMORY_BASIC_INFORMATION = zeroed();
            if VirtualQueryEx(self.raw(), at, &mut info, size_of_val(&info)) == 0 {
                return Err(Error::last_os_error());
            }
            // The game waits for the first touch of such a page: ours would be taken for its own.
            if info.Protect & PAGE_GUARD != 0 {
                return Err(Error::other("the game guards this memory"));
            }
            const EXECUTE: u32 = PAGE_EXECUTE | PAGE_EXECUTE_READ;
            let wanted = if info.Protect & EXECUTE != 0 { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
            let mut old = 0;
            if VirtualProtectEx(self.raw(), at, bytes.len(), wanted, &mut old) == 0 {
                return Err(Error::last_os_error());
            }
            let written = self.write_plain(address, bytes);
            let error = Error::last_os_error();
            VirtualProtectEx(self.raw(), at, bytes.len(), old, &mut old);
            FlushInstructionCache(self.raw(), at, bytes.len());
            if written { Ok(()) } else { Err(error) }
        }
    }

    /// New memory that code can run in, within reach of a jump from `near`.
    pub fn alloc(&self, size: usize, near: Option<u64>) -> Result<u64> {
        let try_at = |at: u64| unsafe {
            let kind = MEM_COMMIT | MEM_RESERVE;
            VirtualAllocEx(self.raw(), at as *const c_void, size, kind, PAGE_EXECUTE_READWRITE) as u64
        };
        let Some(near) = near.filter(|_| self.is_64) else {
            return match try_at(0) {
                0 => Err(Error::last_os_error()),
                at => Ok(at),
            };
        };
        let found = self.free_near(size, near).into_iter().map(try_at).find(|at| *at != 0);
        found.ok_or_else(|| Error::other(format!("no free memory near {near:X}")))
    }

    /// Whether there is room for new memory within reach of a jump from `near`.
    pub fn has_room(&self, size: usize, near: u64) -> bool {
        !self.is_64 || !self.free_near(size, near).is_empty()
    }

    /// The closest place in each free stretch, the nearest first.
    fn free_near(&self, size: usize, near: u64) -> Vec<u64> {
        const REACH: u64 = 0x7000_0000;
        const STEP: u64 = 0x10000;
        let (low, high) = (near.saturating_sub(REACH).max(STEP), near + REACH);
        let mut places = Vec::new();
        let mut at = low;
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = zeroed();
            while at < high && VirtualQueryEx(self.raw(), at as *const c_void, &mut info, size_of_val(&info)) != 0 {
                let end = info.BaseAddress as u64 + info.RegionSize as u64;
                if info.State == MEM_FREE {
                    let first = (info.BaseAddress as u64).max(low).next_multiple_of(STEP);
                    let last = end.min(high).saturating_sub(size as u64) / STEP * STEP;
                    if first <= last {
                        places.push(near.clamp(first, last) / STEP * STEP);
                    }
                }
                if end <= at {
                    break;
                }
                at = end;
            }
        }
        places.sort_by_key(|p| p.abs_diff(near));
        places
    }

    pub fn free(&self, address: u64) -> Result<()> {
        match unsafe { VirtualFreeEx(self.raw(), address as *mut c_void, 0, MEM_RELEASE) } {
            0 => Err(Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// Lets the game read, write and run this memory from now on.
    pub fn allow_everything(&self, address: u64, size: usize) -> Result<()> {
        let mut old = 0;
        match unsafe { VirtualProtectEx(self.raw(), address as *const c_void, size, PAGE_EXECUTE_READWRITE, &mut old) }
        {
            0 => Err(Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// Runs code in a thread of its own. With `wait`, returns once it is done or that long has passed.
    pub fn run_thread(&self, address: u64, wait: Option<std::time::Duration>) -> Result<()> {
        unsafe {
            let start: LPTHREAD_START_ROUTINE = std::mem::transmute(address as usize);
            let thread =
                CreateRemoteThread(self.raw(), std::ptr::null(), 0, start, std::ptr::null(), 0, std::ptr::null_mut());
            if thread.is_null() {
                return Err(Error::last_os_error());
            }
            let done = wait.is_none_or(|w| WaitForSingleObject(thread, w.as_millis() as u32) == WAIT_OBJECT_0);
            CloseHandle(thread);
            if done { Ok(()) } else { Err(Error::other("the thread did not end in time")) }
        }
    }

    fn write_plain(&self, address: u64, bytes: &[u8]) -> bool {
        let mut done = 0;
        let ok = unsafe {
            WriteProcessMemory(self.raw(), address as *const c_void, bytes.as_ptr().cast(), bytes.len(), &mut done)
        };
        ok != 0 && done == bytes.len()
    }
}

impl Memory for Process {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        // Held while reading, so that no breakpoint comes or goes in between.
        let planted = self.planted.read().unwrap_or_else(PoisonError::into_inner);
        let done = self.read_through(address, buffer);
        for (at, plant) in planted.range(address..address.saturating_add(buffer.len() as u64)) {
            let there = &mut buffer[(at - address) as usize];
            // The game may have changed its code itself.
            if *there == INT3 && plant.aside.is_none() {
                *there = plant.byte;
            }
        }
        done
    }
}

impl Process {
    fn read_through(&self, address: u64, buffer: &mut [u8]) -> bool {
        let mut done = 0;
        let ok = unsafe {
            ReadProcessMemory(self.raw(), address as *const c_void, buffer.as_mut_ptr().cast(), buffer.len(), &mut done)
        };
        ok != 0 && done == buffer.len()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.raw()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// A header, a gap and then the code, as Windows lays out a program made with .NET.
    #[test]
    fn code_starts_after_a_gap() {
        let process = Process::open(std::process::id()).unwrap();
        let commit = |at: u64, protect| unsafe { VirtualAlloc(at as *const c_void, 0x1000, MEM_COMMIT, protect) };
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x4000, MEM_RESERVE, PAGE_NOACCESS) } as u64;
        assert_ne!(base, 0);
        let module = Module { name: "made up.exe".into(), path: String::new(), base, size: 0x4000 };
        assert!(!commit(base, PAGE_READONLY).is_null());
        assert_eq!(process.code_start(&module), base, "it has no code");
        assert!(!commit(base + 0x2000, PAGE_EXECUTE_READ).is_null());
        assert_eq!(process.code_start(&module), base + 0x2000);
        unsafe { VirtualFree(base as *mut c_void, 0, MEM_RELEASE) };
    }

    /// Asking a window of our own program for its title waits for the thread that owns it. Ours may be
    /// waiting for whoever lists the programs, and then neither goes on.
    #[test]
    fn programs_are_listed_while_our_window_does_not_answer() {
        let (ready, is_ready) = channel();
        let (end, is_over) = channel::<()>();
        let owner = std::thread::spawn(move || {
            let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (class, title) = (wide("STATIC"), wide("busy"));
            let window = unsafe {
                CreateWindowExW(
                    // It must not take the keyboard from whoever runs the tests.
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP | WS_VISIBLE,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            ready.send(!window.is_null()).unwrap();
            // Busy elsewhere: no message is answered.
            let _ = is_over.recv();
            unsafe { DestroyWindow(window) };
        });
        assert!(is_ready.recv().unwrap(), "no window");
        let (send, listed) = channel();
        std::thread::spawn(move || send.send(list().unwrap()));
        let found = listed.recv_timeout(Duration::from_secs(10));
        drop(end);
        owner.join().unwrap();
        let found = found.expect("listing waits for the window");
        let us = found.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert_eq!(us.window.as_deref(), Some("busy"));
    }
}
