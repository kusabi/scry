//! Which of Windows' functions to lead elsewhere, and whether that is safe. Only reads.

use super::{JUMP, Shape, block_at};
use crate::Memory;
use crate::exports::find;
use crate::moment::decode;
use crate::process::{Module, Process};
use iced_x86::{FlowControl, Instruction, Mnemonic, OpKind, Register};
use std::collections::HashSet;

/// A function that is to be led elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lead {
    pub at: u64,
    pub shape: Shape,
    /// The instructions that the jump covers, the last one maybe only in part.
    pub old: Vec<u8>,
}

/// The same clock is offered by several modules. Some only hand the question on, others have code of their own.
const NAMES: [(Shape, &[&str]); 4] = [
    (
        Shape::Counter,
        &["kernel32.QueryPerformanceCounter", "kernelbase.QueryPerformanceCounter", "ntdll.RtlQueryPerformanceCounter"],
    ),
    (Shape::Ticks64, &["kernel32.GetTickCount64", "kernelbase.GetTickCount64"]),
    (Shape::Ticks32, &["kernel32.GetTickCount", "kernelbase.GetTickCount"]),
    (Shape::Media, &["winmm.timeGetTime", "kernel32.timeGetTime"]),
];

pub(super) enum Plan {
    New {
        leads: Vec<Lead>,
        /// Start and length of the modules that ask for themselves.
        windows: Vec<(u64, u64)>,
    },
    /// They lead to code of ours already.
    Ours(u64),
}

/// Where a jump or call goes to, also through a pointer at a fixed place.
fn target(process: &Process, i: &Instruction) -> Option<u64> {
    match i.op0_kind() {
        OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64 => Some(i.near_branch_target()),
        OpKind::Memory
            if i.segment_prefix() == Register::None
                && i.memory_index() == Register::None
                && matches!(i.memory_base(), Register::None | Register::RIP) =>
        {
            let raw = process.read_vec(i.memory_displacement64(), process.pointer_size())?;
            Some(raw.iter().rev().fold(0, |all, byte| all << 8 | *byte as u64))
        }
        _ => None,
    }
}

/// Where a function that does nothing but jump goes to.
fn jump_of(process: &Process, at: u64) -> Option<u64> {
    // 32-bit functions like that start with: mov edi,edi; push ebp; mov ebp,esp; pop ebp.
    let is_padded = process.read_vec(at, 6).is_some_and(|b| b == [0x8b, 0xff, 0x55, 0x8b, 0xec, 0x5d]);
    let at = if is_padded && !process.is_64 { at + 6 } else { at };
    let i = decode(process, at, process.is_64)?;
    (i.mnemonic() == Mnemonic::Jmp).then(|| target(process, &i)).flatten()
}

struct Look<'a> {
    process: &'a Process,
    modules: &'a [Module],
}

impl Look<'_> {
    fn module(&self, at: u64) -> Option<&Module> {
        self.modules.iter().find(|m| (m.base..m.base + m.size).contains(&at))
    }

    /// Follows jumps to where a function really is. An error is where it leaves Windows' own code.
    fn landing(&self, mut at: u64) -> Result<u64, u64> {
        for _ in 0..8 {
            let Some(next) = jump_of(self.process, at) else { break };
            if !self.module(next).is_some_and(|m| m.is_system()) {
                return Err(next);
            }
            at = next;
        }
        Ok(at)
    }

    /// All instructions that a function may get to by itself, up to a limit.
    fn body(&self, at: u64) -> Vec<Instruction> {
        let (mut out, mut seen, mut open) = (Vec::new(), HashSet::new(), vec![at]);
        while let Some(at) = open.pop() {
            if out.len() >= 1000 || !seen.insert(at) {
                continue;
            }
            let Some(i) = decode(self.process, at, self.process.is_64) else { continue };
            match i.flow_control() {
                FlowControl::Return | FlowControl::Interrupt | FlowControl::Exception => {}
                FlowControl::UnconditionalBranch => open.push(i.near_branch_target()),
                FlowControl::IndirectBranch => {
                    let next = target(self.process, &i).filter(|next| self.module(*next).is_some());
                    open.extend(next);
                }
                FlowControl::ConditionalBranch => open.extend([i.next_ip(), i.near_branch_target()]),
                _ => open.push(i.next_ip()),
            }
            out.push(i);
        }
        out
    }

    /// Whether a function asks one of the others, which would count the speed twice. Goes into the helpers within
    /// its own module, but not into other modules: what Windows does to start up or wait is not the answer.
    fn asks_another(&self, at: u64, others: &[u64], depth: u32) -> bool {
        self.body(at).iter().any(|i| {
            if others.contains(&i.ip()) {
                return true;
            }
            if !matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall) {
                return false;
            }
            let Some(to) = target(self.process, i).and_then(|to| self.landing(to).ok()) else { return false };
            let is_near = self.module(to).map(|m| m.base) == self.module(at).map(|m| m.base);
            others.contains(&to) || depth > 0 && is_near && self.asks_another(to, others, depth - 1)
        })
    }

    /// The instructions that a jump at the start covers, when they can be moved.
    fn start(&self, at: u64) -> Result<Vec<u8>, &'static str> {
        let mut length = 0;
        while length < JUMP {
            let i = decode(self.process, at + length, self.process.is_64).ok_or("its code cannot be read")?;
            length += i.len() as u64;
            match i.flow_control() {
                FlowControl::Next => {}
                // Who comes back from it has to find what was there.
                FlowControl::Call | FlowControl::IndirectCall if length >= JUMP => {}
                _ => return Err("it is too short, or something has changed it"),
            }
        }
        let is_into = |i: &Instruction| {
            matches!(i.flow_control(), FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch)
                && (at + 1..at + length).contains(&i.near_branch_target())
        };
        if self.body(at).iter().any(is_into) {
            return Err("it jumps back to its own start");
        }
        self.process.read_vec(at, length as usize).ok_or("its code cannot be read")
    }
}

pub(super) fn plan(process: &Process, modules: &[Module]) -> Result<Plan, String> {
    // A 32-bit game has a second set of these modules, for Windows' own use.
    let modules: Vec<Module> =
        modules.iter().filter(|m| process.is_64 || m.base + m.size <= u32::MAX as u64).cloned().collect();
    let look = Look { process, modules: &modules };
    let mut found: Vec<(u64, Shape, &str)> = Vec::new();
    for (shape, names) in NAMES {
        for name in names {
            let Some(at) = find(process, &modules, name) else { continue };
            match look.landing(at) {
                Ok(at) if found.iter().any(|f| f.0 == at) => {}
                Ok(at) => found.push((at, shape, name)),
                Err(to) => match block_at(process, to) {
                    Some(block) => return Ok(Plan::Ours(block)),
                    None => {
                        return Err(format!(
                            "{name} was changed already, by a cheat that is on or by another program: \
                             turn that off first"
                        ));
                    }
                },
            }
        }
    }
    let is_core = |m: &&Module| ["ntdll.dll", "kernelbase.dll"].contains(&m.name.to_lowercase().as_str());
    let windows: Vec<(u64, u64)> = modules.iter().filter(is_core).map(|m| (m.base, m.size)).collect();
    // Those get the real time from the others, so nothing counts twice there.
    let gets_real_time = |at: u64| windows.iter().any(|(start, length)| (*start..start + length).contains(&at));
    let places: Vec<u64> = found.iter().map(|f| f.0).collect();
    found.retain(|(at, ..)| {
        let others: Vec<u64> = places.iter().copied().filter(|other| other != at).collect();
        gets_real_time(*at) || !look.asks_another(*at, &others, 2)
    });
    for wanted in [Shape::Counter, Shape::Ticks64] {
        if !found.iter().any(|f| f.1 == wanted) {
            return Err("Windows' clock functions were not found in this game".into());
        }
    }
    let lead = |(at, shape, name): (u64, Shape, &str)| {
        let old = look.start(at).map_err(|why| format!("{name} cannot be changed safely: {why}"))?;
        Ok(Lead { at, shape, old })
    };
    let leads = found.into_iter().map(lead).collect::<Result<_, String>>()?;
    Ok(Plan::New { leads, windows })
}
