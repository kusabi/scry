//! Asking Mono in the game itself for what cannot be read from outside, the way the original's Mono collector does.
//!
//! Without a library of our own and without a thread that stays: a page of memory in the game holds a few
//! instructions, and each question runs them in a thread that ends with the answer. The thread tells Mono that it is
//! there, goes to the domain, calls one function of Mono and leaves again. Every pointer that is given to Mono was
//! checked against memory right before.

use super::getter::Getter;
use super::{Home, mono};
use crate::process::{Module, Process};
use crate::speed::place;
use crate::{Memory, exports};
use std::sync::Arc;
use std::time::Duration;

const SIZE: usize = 0x1000;
/// The page begins with this, so that it is known again, then the number of the Scry that made it.
const MAGIC: &[u8; 16] = b"scry collector 1";
const OWNER: u64 = 0x10;
const CODE: u64 = 0x20;
/// Where in the page the numbers for the code are, each 8 bytes.
const DATA: u64 = 0x800;
const ATTACH: u64 = 0;
const DETACH: u64 = 0x08;
const SET: u64 = 0x10;
const FUNCTION: u64 = 0x18;
const ROOT: u64 = 0x20;
const DOMAIN: u64 = 0x28;
const ARGS: u64 = 0x30;
const THREAD: u64 = 0x48;
const RESULT: u64 = 0x50;
const DONE: u64 = 0x58;
const SLOTS: usize = 0x60;
/// Longer than any answer takes, unless the game stands still.
const PATIENCE: Duration = Duration::from_secs(5);

const CODE_64: &str = "
  push rbx
  sub rsp,20
  mov rbx,DATA
  mov rcx,[rbx+20]
  call qword ptr [rbx]
  mov [rbx+48],rax
  test rax,rax
  je out
  mov rcx,[rbx+28]
  xor edx,edx
  call qword ptr [rbx+10]
  test eax,eax
  je leave_mono
  mov rcx,[rbx+30]
  mov rdx,[rbx+38]
  mov r8,[rbx+40]
  call qword ptr [rbx+18]
  mov [rbx+50],rax
  mov byte ptr [rbx+58],1
  mov rcx,[rbx+20]
  xor edx,edx
  call qword ptr [rbx+10]
leave_mono:
  mov rcx,[rbx+48]
  call qword ptr [rbx+8]
out:
  xor eax,eax
  add rsp,20
  pop rbx
  ret
";

/// Mono takes what it is given from the stack here, and leaves it there.
const CODE_32: &str = "
  push ebx
  mov ebx,DATA
  push dword ptr [ebx+20]
  call dword ptr [ebx]
  add esp,4
  mov [ebx+48],eax
  test eax,eax
  je out
  push 0
  push dword ptr [ebx+28]
  call dword ptr [ebx+10]
  add esp,8
  test eax,eax
  je leave_mono
  push dword ptr [ebx+40]
  push dword ptr [ebx+38]
  push dword ptr [ebx+30]
  call dword ptr [ebx+18]
  add esp,0C
  mov [ebx+50],eax
  mov byte ptr [ebx+58],1
  push 0
  push dword ptr [ebx+20]
  call dword ptr [ebx+10]
  add esp,8
leave_mono:
  push dword ptr [ebx+48]
  call dword ptr [ebx+8]
  add esp,4
out:
  xor eax,eax
  pop ebx
  ret 4
";

/// The page in the game. Dropping it gives the memory back.
pub struct Collector {
    process: Arc<Process>,
    at: u64,
    root: u64,
    get_method: u64,
    compile: u64,
    /// A thread did not come back: it may still run in the page.
    is_stuck: bool,
}

impl Collector {
    /// Whether a page of ours is in the game, also one that a Scry left behind which was killed.
    pub fn is_in(process: &Process) -> bool {
        !pages(process).is_empty()
    }

    /// Puts the page into the game and asks Mono one harmless question through it.
    pub fn attach(process: Arc<Process>, modules: &[Module]) -> Result<Collector, String> {
        let memory: &Process = &process;
        let module = mono::module(modules).ok_or("this game has no Mono")?;
        let function = |name: &str| {
            let found = exports::find(memory, modules, &format!("{}.{name}", module.name));
            found.ok_or_else(|| format!("this game's Mono has no {name}"))
        };
        let get_root = function("mono_get_root_domain")?;
        let (attach, detach) = (function("mono_thread_attach")?, function("mono_thread_detach")?);
        let set = function("mono_domain_set")?;
        let (get_method, compile) = (function("mono_get_method")?, function("mono_compile_method")?);
        let word = process.pointer_size();
        let pointer = |at: u64, size: usize| {
            let mut raw = [0; 8];
            memory.read(at, raw.get_mut(..size)?).then(|| u64::from_le_bytes(raw))
        };
        let root = Getter::new(memory, get_root, word == 8).and_then(|g| g.run(0, &mut |at, size| pointer(at, size)));
        let root = root.filter(|root| *root != 0).ok_or("the game's Mono has not begun yet")?;

        // What a Scry left that is gone is of no use to anybody.
        for (page, owner) in pages(memory) {
            if Process::open(owner).map_or(true, |p| !p.is_alive()) {
                _ = memory.free(page);
            }
        }
        let at = process.alloc(SIZE, None).map_err(|e| format!("cannot get memory in the game: {e}"))?;
        let mut collector = Collector { process, at, root, get_method, compile, is_stuck: false };
        let text = if word == 8 { CODE_64 } else { CODE_32 };
        let code = place(text, at + CODE, word == 8, &[("DATA", at + DATA)])?;
        collector.write(at + CODE, &code)?;
        collector.write(at + OWNER, &std::process::id().to_le_bytes())?;
        collector.write(at, MAGIC)?;
        for (slot, value) in [(ATTACH, attach), (DETACH, detach), (SET, set), (ROOT, root)] {
            collector.write(at + DATA + slot, &value.to_le_bytes())?;
        }
        // The one question whose answer we know already.
        if collector.call(root, get_root, [0; 3])? != root {
            return Err("the game's Mono did not answer as it should".into());
        }
        Ok(collector)
    }

    /// Has the method compiled, which the game does itself the first time it runs it, and says where the code is.
    /// `token` and `name` are those of the method in its file.
    pub fn compile(&mut self, home: Home, token: u32, name: &str) -> Result<u64, String> {
        let word = self.process.pointer_size() as u64;
        if !self.process.read(home.image, &mut [0; 8]) || !self.process.read(home.domain, &mut [0; 8]) {
            return Err("the game has unloaded that class".into());
        }
        let method = self.call(home.domain, self.get_method, [home.image, token as u64, 0])?;
        // Only what looks in every way like the method that was asked for goes back to Mono.
        let read = |at: u64, len: usize| self.process.read_vec(at, len);
        let is_right = method != 0 && read(method + 4, 4).is_some_and(|b| b == token.to_le_bytes()) && {
            let at = read(method + 8 + 2 * word, word as usize);
            let at = at.map(|b| b.iter().rev().fold(0, |all, b| all << 8 | *b as u64));
            let wanted: Vec<u8> = name.bytes().chain([0]).collect();
            at.and_then(|at| read(at, wanted.len())).is_some_and(|there| there == wanted)
        };
        if !is_right {
            return Err(format!("Mono did not find {name}"));
        }
        let code = self.call(home.domain, self.compile, [method, 0, 0])?;
        if code == 0 || !self.process.read(code, &mut [0]) {
            return Err(format!("Mono could not compile {name}"));
        }
        Ok(code)
    }

    fn write(&self, at: u64, bytes: &[u8]) -> Result<(), String> {
        self.process.write(at, bytes).map_err(|e| format!("cannot write into the game: {e}"))
    }

    fn call(&mut self, domain: u64, function: u64, args: [u64; 3]) -> Result<u64, String> {
        if self.is_stuck {
            return Err("the last question to Mono was never answered: detach the collector first".into());
        }
        let data = self.at + DATA;
        for (i, value) in args.into_iter().enumerate() {
            self.write(data + ARGS + 8 * i as u64, &value.to_le_bytes())?;
        }
        self.write(data + FUNCTION, &function.to_le_bytes())?;
        self.write(data + DOMAIN, &domain.to_le_bytes())?;
        self.write(data + THREAD, &[0; SLOTS - THREAD as usize])?;
        if let Err(e) = self.process.run_thread(self.at + CODE, Some(PATIENCE)) {
            // Windows names its own errors: without one the thread is there, and has not ended.
            self.is_stuck = e.raw_os_error().is_none();
            return Err(format!("cannot ask the game's Mono: {e}"));
        }
        let answer = self.process.read_vec(data + RESULT, (DONE - RESULT) as usize + 1);
        match answer {
            Some(answer) if answer.last() == Some(&1) => Ok(u64::from_le_bytes(std::array::from_fn(|i| answer[i]))),
            _ if domain == self.root => Err("the game's Mono would not take a question".into()),
            _ => Err("the game's Mono would not go to where that class is".into()),
        }
    }
}

/// Where pages of ours are, with the number of the Scry of each.
fn pages(process: &Process) -> Vec<(u64, u32)> {
    let fits = process.regions().into_iter().filter(|r| r.executable && r.writable && r.size == SIZE as u64);
    let owner = |at: u64| {
        let head = process.read_vec(at, CODE as usize)?;
        let owner = head[OWNER as usize..][..4].try_into().ok()?;
        head.starts_with(MAGIC).then(|| (at, u32::from_le_bytes(owner)))
    };
    fits.filter_map(|r| owner(r.base)).collect()
}

impl Drop for Collector {
    fn drop(&mut self) {
        if !self.is_stuck && self.process.is_alive() {
            _ = self.process.free(self.at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// That it works is tried on real versions of Mono: `--example collector`.
    #[test]
    fn the_code_assembles() {
        for (code, is_64) in [(CODE_64, true), (CODE_32, false)] {
            let bytes = place(code, 0x1000_0000, is_64, &[("DATA", 0x1000_0800)]).unwrap();
            assert!(!bytes.is_empty() && bytes.len() < DATA as usize);
        }
    }
}
