//! Breakpoints in the game's code, for when the processor has no place left: the first byte of the instruction
//! is replaced by `int3`. Whoever reads or writes memory through [`Process`] does not see it.
//!
//! To go on from one, a thread needs the real byte for a moment. The others stand still meanwhile, or they would
//! run past it.

use super::*;
use crate::moment::decode;
use iced_x86::{Instruction, Mnemonic};

pub(super) struct Pass {
    pub(super) thread: u32,
    at: u64,
    /// The report after the instruction is also what a step waits for.
    pub(super) is_step: bool,
    pushes_flags: bool,
    /// Empty once it has taken too long.
    frozen: Vec<u32>,
}

/// Whether a breakpoint can be in the code there. The kernel may keep a thread waiting for others in a call to
/// it, and those stand still while the breakpoint is passed.
pub(super) fn can_plant(process: &Process, address: u64) -> bool {
    decode(process, address, process.is_64).is_some_and(|i| i.mnemonic() != Mnemonic::Syscall)
}

pub(super) fn pushes_flags(process: &Process, address: u64) -> bool {
    let code = decode(process, address, process.is_64);
    code.is_some_and(|i| is_push_of_flags(&i))
}

pub(super) fn is_push_of_flags(i: &Instruction) -> bool {
    matches!(i.mnemonic(), Mnemonic::Pushfq | Mnemonic::Pushfd | Mnemonic::Pushf)
}

fn in_code(wanted: &[Arc<Watch>]) -> HashSet<u64> {
    wanted.iter().filter(|w| w.is_in_code()).map(|w| w.address).collect()
}

impl Debugger<'_> {
    pub(super) fn is_planted(&self, address: u64) -> bool {
        self.planted.contains(&address)
    }

    pub(super) fn needs_planting(&self, wanted: &[Arc<Watch>]) -> bool {
        in_code(wanted) != self.planted
    }

    /// Puts breakpoints in the code and takes them out, as wanted.
    pub(super) fn plant(&mut self, wanted: &[Arc<Watch>]) {
        let new = in_code(wanted);
        // Right now it is out, for a thread that passes it.
        let lifted = self.pass.as_ref().map(|pass| pass.at);
        for at in self.planted.difference(&new).filter(|at| Some(**at) != lifted) {
            self.process.uproot(*at);
        }
        for at in new.difference(&self.planted).filter(|at| Some(**at) != lifted) {
            if !self.process.plant(*at) {
                *locked(&self.shared.refused) = Some(format!("cannot set a breakpoint at {at:X}"));
            }
        }
        self.once_planted.extend(&new);
        self.planted = new;
    }

    /// Whether an `int3` that was met is one of ours. It may have been taken out since.
    pub(super) fn is_ours(&self, address: u64) -> bool {
        let is_there = || self.process.read_vec(address, 1).is_some_and(|b| b[0] == 0xcc);
        self.is_planted(address) || self.once_planted.contains(&address) && !is_there()
    }

    /// The breakpoints in the code at an address.
    pub(super) fn planted_at(&self, address: u64) -> Vec<Arc<Watch>> {
        if !self.is_planted(address) {
            return Vec::new();
        }
        let wanted = locked(&self.shared.wanted);
        wanted.iter().filter(|w| w.is_in_code() && w.address == address).cloned().collect()
    }

    /// Takes the breakpoint out for a thread that is about to go on from it, and holds the others.
    pub(super) fn begin_pass(&mut self, thread: u32, at: u64, is_step: bool) {
        self.end_pass();
        self.process.uproot(at);
        let others = self.threads.iter().filter(|(id, _)| **id != thread);
        let frozen = others.filter(|(_, handle)| unsafe { SuspendThread(**handle as HANDLE) } != u32::MAX);
        let frozen = frozen.map(|(id, _)| *id).collect();
        let pushes_flags = pushes_flags(&self.process, at);
        self.pass = Some(Pass { thread, at, is_step, pushes_flags, frozen });
    }

    /// Puts it back, and lets the others go. Returns whether a step waited for this, and whether the flags are
    /// on the stack now.
    pub(super) fn end_pass(&mut self) -> Option<(bool, bool)> {
        let pass = self.pass.take()?;
        if self.is_planted(pass.at) {
            self.process.plant(pass.at);
        }
        self.thaw(pass.frozen);
        Some((pass.is_step, pass.pushes_flags))
    }

    fn thaw(&self, frozen: Vec<u32>) {
        for handle in frozen.iter().filter_map(|id| self.threads.get(id)) {
            unsafe { ResumeThread(*handle as HANDLE) };
        }
    }

    /// Nothing has happened for a while. The thread may itself be held by one of the others, as .NET does when it
    /// cleans up, so those have to go on. One of them may slip past the breakpoint now.
    pub(super) fn hurry_pass(&mut self) {
        if let Some(pass) = &mut self.pass {
            let frozen = std::mem::take(&mut pass.frozen);
            self.thaw(frozen);
        }
    }

    pub(super) fn is_passing(&self, thread: u32) -> bool {
        self.pass.as_ref().is_some_and(|pass| pass.thread == thread)
    }

    pub(super) fn is_holding(&self) -> bool {
        self.pass.as_ref().is_some_and(|pass| !pass.frozen.is_empty())
    }

    /// Another thread is passing a breakpoint: this one has to wait with what it has to say.
    pub(super) fn has_to_wait(&self, thread: u32) -> bool {
        self.pass.as_ref().is_some_and(|pass| pass.frozen.contains(&thread))
    }

    /// A thread that started while another one passes a breakpoint.
    pub(super) fn freeze_new(&mut self, thread: u32) {
        if let (Some(pass), Some(handle)) = (&mut self.pass, self.threads.get(&thread))
            && !pass.frozen.is_empty()
            && unsafe { SuspendThread(*handle as HANDLE) } != u32::MAX
        {
            pass.frozen.push(thread);
        }
    }
}
