//! Stopping the game at a place, and going on from there one step at a time.
//!
//! Windows holds all threads of the game for as long as a report of its debugger is not answered. So a stop
//! is a report that waits for the user, and reading and writing the game's memory goes on as always.

use super::*;
use crate::calls::calls;
use crate::moment::{FloatRegister, decode};
use crate::trace::End;
use iced_x86::{FlowControl, Instruction, Mnemonic, Register};
use std::sync::mpsc::Receiver;

/// How far to go from where a thread stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// One instruction, also into what it calls.
    Into,
    /// One instruction, with all that it calls.
    Over,
    /// Until the function returns.
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Breakpoint,
    /// A watched value was used. By which instruction, where that can be told.
    Used(Option<u64>),
    Step,
    /// The user wanted it to, right then.
    Pause,
}

/// How a thread comes to report.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Came {
    /// The processor watched the place.
    Reported,
    /// We asked for a report after one instruction.
    Stepped,
    /// It met a breakpoint in the code.
    Planted,
}

/// Stands for the place of the next instruction where the number of a register is asked for.
pub const INSTRUCTION: usize = 16;

/// The whole game stands still, one of its threads right before an instruction.
#[derive(Clone, Debug)]
pub struct Stop {
    /// Goes up with each stop, whatever the game.
    pub id: u64,
    pub why: Why,
    pub moment: Arc<Moment>,
}

#[derive(Clone, Debug, Default)]
pub enum Flow {
    #[default]
    Runs,
    /// On its way to where a step ends.
    Steps,
    Stopped(Stop),
}

pub(super) enum Command {
    Go,
    Step(Step),
    RunTo(u64),
    Pause,
    Trace(Arc<Trace>),
    SetRegister(usize, u64),
    SetFloat(FloatRegister, [u8; 16]),
    /// Bits of the flags to set and to clear.
    SetFlags(u32, u32),
}

/// A step that is under way.
pub(super) struct Way {
    /// None: whichever thread gets there.
    thread: Option<u32>,
    /// Where it ends, for a pause wherever it may. Without any the thread reports after its next instruction.
    until: Vec<Arc<Watch>>,
    is_pause: bool,
    /// The thread has its stack at least here by then, or it is in a call further in.
    above: u64,
    out: Out,
    since: Instant,
}

/// What is left of leaving a function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Out {
    No,
    Goes,
    /// Only the return itself.
    Returns,
}

/// What stops the game in the meantime belongs to the step for that long, not to other threads: code that
/// many threads run would otherwise make one jump from thread to thread.
const OWN: Duration = Duration::from_secs(1);
const NO_ROOM: &str = "the game cannot be stopped at that place while the processor's four places are all in use";
/// In the flags: report after the next instruction.
pub(super) const TRAP: u32 = 1 << 8;

impl Way {
    fn to(thread: Option<u32>, until: Vec<Arc<Watch>>, above: u64) -> Way {
        Way { thread, until, is_pause: false, above, out: Out::No, since: Instant::now() }
    }
}

fn edit_noted<T: Registers>(bytes: &mut [u8], change: impl FnOnce(&mut dyn Registers) -> bool) -> bool {
    let Some(mut context) = read_context::<T>(bytes) else { return false };
    if change(&mut context) {
        // It is as long as what it was read from.
        unsafe { bytes.as_mut_ptr().cast::<T>().write_unaligned(context) };
    }
    true
}

/// The registers of a thread, whatever its kind of program.
trait Registers {
    fn registers(&self) -> [u64; 17];
    fn set(&mut self, register: usize, value: u64) -> bool;
    /// True, as they are to be written back.
    fn flags(&mut self, set: u32, clear: u32) -> bool;
    /// Those for numbers with a fraction, as fxsave writes them.
    fn floats(&mut self) -> &mut [u8; 512];
}

macro_rules! registers {
    ($context:ty, $number:ty, $ip:ident, $floats:ident, $($name:ident)*) => {
        impl Registers for $context {
            fn registers(&self) -> [u64; 17] {
                let mut out = [0; 17];
                for (to, from) in out.iter_mut().zip([$(self.$name as u64),*]) {
                    *to = from;
                }
                out[INSTRUCTION] = self.$ip as u64;
                out
            }

            fn set(&mut self, register: usize, value: u64) -> bool {
                if register == INSTRUCTION {
                    self.$ip = value as $number;
                } else if let Some(place) = [$(&mut self.$name),*].into_iter().nth(register) {
                    *place = value as $number;
                }
                true
            }

            fn flags(&mut self, set: u32, clear: u32) -> bool {
                self.EFlags = self.EFlags & !clear | set;
                true
            }

            fn floats(&mut self) -> &mut [u8; 512] {
                // Plain numbers, 512 bytes of them in either kind.
                unsafe { &mut *(&raw mut self.$floats).cast() }
            }
        }
    };
}

registers!(CONTEXT, u64, Rip, Anonymous, Rax Rcx Rdx Rbx Rsp Rbp Rsi Rdi R8 R9 R10 R11 R12 R13 R14 R15);
registers!(WOW64_CONTEXT, u32, Eip, ExtendedRegisters, Eax Ecx Edx Ebx Esp Ebp Esi Edi);

impl Watcher {
    pub fn flow(&self) -> Flow {
        locked(&self.shared.flow).clone()
    }

    /// Goes on from a stop, or gives up a step so that the game just runs.
    pub fn go(&self) {
        self.tell(Command::Go, Flow::Runs);
    }

    /// Does nothing unless the game is stopped.
    pub fn step(&self, step: Step) {
        if matches!(self.flow(), Flow::Stopped(_)) {
            self.tell(Command::Step(step), Flow::Steps);
        }
    }

    /// Runs until any thread gets to the instruction at an address.
    pub fn run_to(&self, address: u64) {
        self.tell(Command::RunTo(address), Flow::Steps);
    }

    /// Stops as soon as any thread does something.
    pub fn pause(&self) {
        if !matches!(self.flow(), Flow::Stopped(_)) {
            self.tell(Command::Pause, Flow::Steps);
        }
    }

    /// Changes a register of the thread that stopped, by its number in a [`Moment`] or as [`INSTRUCTION`].
    pub fn set_register(&self, register: usize, value: u64) {
        if matches!(self.flow(), Flow::Stopped(_)) {
            self.send(Command::SetRegister(register, value));
        }
    }

    /// The same for a number with a fraction.
    pub fn set_float(&self, register: FloatRegister, value: [u8; 16]) {
        if matches!(self.flow(), Flow::Stopped(_)) {
            self.send(Command::SetFloat(register, value));
        }
    }

    /// Sets and clears bits of the flags.
    pub fn set_flags(&self, set: u32, clear: u32) {
        if matches!(self.flow(), Flow::Stopped(_)) {
            self.send(Command::SetFlags(set, clear));
        }
    }

    fn send(&self, command: Command) {
        self.shared.sent.fetch_add(1, Relaxed);
        let _ = self.commands.send(command);
    }

    /// Whether the last thing it was told to do is done, or has begun for one that takes its time.
    pub fn has_obeyed(&self) -> bool {
        self.shared.obeyed.load(Relaxed) == self.shared.sent.load(Relaxed) || self.shared.done.load(Relaxed)
    }

    pub(super) fn tell(&self, command: Command, flow: Flow) {
        // Said before it is done: a step can be over, and the next stop published, before we get any further.
        let mut now = locked(&self.shared.flow);
        if self.is_running() {
            self.send(command);
            *now = flow;
        }
    }

    /// What went wrong with the last step or change, once.
    pub fn take_refusal(&self) -> Option<String> {
        locked(&self.shared.refused).take()
    }

    /// What went wrong while the game ran, once.
    pub fn take_problem(&self) -> Option<String> {
        locked(&self.shared.problem).take()
    }
}

impl Debugger<'_> {
    fn publish(&self, flow: Flow) {
        *locked(&self.shared.flow) = flow;
    }

    /// Does what the user wants next. Waits a little for it while the game is stopped.
    pub(super) fn obey(&mut self, commands: &Receiver<Command>) {
        // Windows has not told us about the game yet, or a thread is about to be past a breakpoint.
        if self.threads.is_empty() || self.is_holding() {
            return;
        }
        let command = match self.held {
            Some(_) => commands.recv_timeout(Duration::from_millis(10)).ok(),
            None => commands.try_recv().ok(),
        };
        let Some(command) = command else { return };
        self.carry_out(command);
        self.shared.obeyed.fetch_add(1, Relaxed);
    }

    fn carry_out(&mut self, command: Command) {
        // What was turned on or off before it counts already.
        self.settle();
        if let Command::SetRegister(register, value) = command {
            return self.change_register(register, value);
        }
        if let Command::SetFloat(register, value) = command {
            return self.change_float(register, value);
        }
        if let Command::SetFlags(set, clear) = command {
            return self.edit_held(|debugger, moment| {
                let done = debugger.edit_context(moment.thread, false, |c| c.flags(set, clear));
                if done {
                    moment.flags = moment.flags & !clear | set;
                }
                done
            });
        }
        self.end_way();
        let held = self.held.clone();
        if let Command::Trace(trace) = command {
            self.publish(Flow::Runs);
            let trap = self.begin_trace(trace, held.as_ref().map(|held| &*held.moment));
            return self.release(trap);
        }
        // Both would tell the thread what to do next.
        if self.is_recording() && !matches!(command, Command::Go) {
            self.end_trace(End::Stopped);
        }
        let done = match (&command, &held) {
            (Command::Go | Command::Trace(_), _) => Ok(false),
            (Command::SetRegister(..) | Command::SetFloat(..) | Command::SetFlags(..), _) => Ok(false),
            (Command::Pause, None) => {
                self.pause();
                Ok(false)
            }
            (Command::RunTo(address), _) => self.until(*address).map(|until| {
                self.way = Some(Way::to(None, vec![until], 0));
                false
            }),
            (Command::Step(Step::Out), Some(held)) => self.leave_function(&held.moment),
            (Command::Step(step), Some(held)) => {
                self.set_off(held.moment.thread, &held.moment, *step == Step::Over, Out::No)
            }
            (Command::Step(_), None) | (Command::Pause, Some(_)) => Ok(false),
        };
        match done {
            Ok(trap) => {
                self.publish(if self.way.is_some() { Flow::Steps } else { Flow::Runs });
                self.release(trap);
            }
            Err(problem) => {
                *locked(&self.shared.refused) = Some(problem);
                self.publish(held.map_or(Flow::Runs, Flow::Stopped));
            }
        }
    }

    /// Lets the game go on from a stop. With `trap` its thread reports after one instruction.
    pub(super) fn release(&mut self, trap: bool) {
        if let Some(stop) = self.held.take() {
            let thread = stop.moment.thread;
            self.set_flags(thread, stop.moment.ip, trap);
            self.go_on(thread, DBG_CONTINUE);
        }
    }

    /// Straight to where the function returns to, if its program says where that is. Else one instruction after
    /// the other, up to the return: what the stack looks like may mislead.
    fn leave_function(&mut self, moment: &Moment) -> Result<bool, String> {
        let regions = self.process.regions();
        let is_code = |at: u64| regions.iter().any(|r| r.executable && at >= r.base && at - r.base < r.size);
        let modules = self.process.modules().unwrap_or_default();
        let caller = calls(&*self.process, &modules, self.process.is_64, moment, is_code).into_iter().next();
        let Some(call) = caller.filter(|call| call.is_certain) else {
            return self.set_off(moment.thread, moment, true, Out::Goes);
        };
        let until = self.until(call.returns_to)?;
        let above = moment.stack_at() + call.offset as u64 + self.process.pointer_size() as u64;
        self.way = Some(Way::to(Some(moment.thread), vec![until], above));
        Ok(false)
    }

    /// The way to where a step ends, or the next part of it. Returns whether the thread has to report after
    /// its next instruction.
    fn set_off(&mut self, thread: u32, moment: &Moment, over: bool, out: Out) -> Result<bool, String> {
        let code = decode(&*self.process, moment.ip, self.process.is_64);
        let out = match (&code, out) {
            (Some(i), Out::Goes) if i.flow_control() == FlowControl::Return => Out::Returns,
            _ => out,
        };
        let end = code.as_ref().and_then(|i| self.beyond(i, moment, over));
        let until = end.map(|(address, _)| self.until(address)).transpose()?;
        let trap = until.is_none();
        self.pushes(moment, code.as_ref().filter(|_| trap));
        let above = end.map_or(0, |(_, above)| above);
        self.way = Some(Way { out, ..Way::to(Some(thread), until.into_iter().collect(), above) });
        Ok(trap)
    }

    /// Notes where a thread is about to put the flags, with our mark in them, if that is what it does next.
    pub(super) fn pushes(&mut self, moment: &Moment, next: Option<&Instruction>) {
        match next.filter(|i| plant::is_push_of_flags(i)) {
            Some(i) => {
                let at = moment.stack_at().wrapping_add_signed(i.stack_pointer_increment() as i64);
                self.pushing.insert(moment.thread, at)
            }
            None => self.pushing.remove(&moment.thread),
        };
    }

    /// Where the thread is once all of an instruction is done, if one report after it would come too early or
    /// not at all. And where its stack is by then.
    pub(super) fn beyond(&self, i: &Instruction, moment: &Moment, over: bool) -> Option<(u64, u64)> {
        let top = moment.stack_at();
        let is_call = matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall);
        let repeats = i.is_string_instruction() && (i.has_rep_prefix() || i.has_repne_prefix());
        // Into Windows' kernel, for a 32-bit program through its 64-bit side: nobody can look in there.
        let leaves = i.mnemonic() == Mnemonic::Syscall
            || !self.process.is_64
                && (i.is_call_far() || i.is_call_far_indirect() || is_call && i.memory_segment() == Register::FS);
        if !self.process.is_64 && (i.is_jmp_far() || i.is_jmp_far_indirect()) {
            let mut raw = [0; 4];
            return self.process.read(top, &mut raw).then(|| (u32::from_le_bytes(raw) as u64, top + 4));
        }
        (leaves || over && (is_call || repeats)).then(|| (i.next_ip(), top))
    }

    /// Every thread is to report after its next instruction, or once it is back from Windows. The first to do so
    /// is where the game stops, the others go on unnoticed.
    fn pause(&mut self) {
        self.way = Some(Way { is_pause: true, ..Way::to(None, Vec::new(), 0) });
        for id in self.threads.keys().copied().collect::<Vec<_>>() {
            self.pause_thread(id);
        }
    }

    /// One thread more for a pause that is under way.
    pub(super) fn pause_thread(&mut self, id: u32) {
        if !self.way.as_ref().is_some_and(|way| way.is_pause) || self.hidden.contains_key(&id) || self.has_to_wait(id) {
            return;
        }
        if let Some(pass) = self.pass.as_mut().filter(|pass| pass.thread == id) {
            pass.is_step = true;
            return;
        }
        let Some(handle) = self.threads.get(&id).map(|t| *t as HANDLE) else { return };
        if unsafe { SuspendThread(handle) } == u32::MAX {
            return;
        }
        let mut ip = 0;
        self.edit_context(id, false, |c| {
            ip = c.registers()[INSTRUCTION];
            false
        });
        // Busy with our handler: it is left to finish. What it reports is on its way anyway.
        if self.veh.as_ref().is_some_and(|veh| veh.has(ip)) {
        } else if self.is_back_from_windows(ip) {
            // The mark in the flags gets lost in there. Many threads wait at the same place.
            let is_new = |way: &Way| !way.until.iter().any(|w| w.address == ip);
            if self.way.as_ref().is_some_and(is_new)
                && let Ok(until) = self.until(ip)
                && let Some(way) = &mut self.way
            {
                way.until.push(until);
            }
        } else if !self.is_planted(ip) && !plant::pushes_flags(&self.process, ip) {
            self.trapped.insert(id);
            self.edit_context(id, false, |c| c.flags(TRAP, 0));
        }
        unsafe { ResumeThread(handle) };
    }

    /// Whether a thread that stands at `ip` is in a call to the kernel, for all one can see.
    fn is_back_from_windows(&self, ip: u64) -> bool {
        let before = |bytes: &[u8]| {
            let at = ip.wrapping_sub(bytes.len() as u64);
            self.process.read_vec(at, bytes.len()).is_some_and(|there| there == bytes)
        };
        match self.process.is_64 {
            true => before(&[0x0f, 0x05]),
            // call edx, call fs:[C0]
            false => before(&[0xff, 0xd2]) || before(&[0x64, 0xff, 0x15, 0xc0, 0, 0, 0]),
        }
    }

    fn change_register(&mut self, register: usize, value: u64) {
        let value = if self.process.is_64 { value } else { value & 0xffff_ffff };
        self.edit_held(|debugger, moment| {
            let done = debugger.set_register(moment.thread, register, value);
            if done {
                match moment.registers.get_mut(register) {
                    Some(place) => *place = value,
                    None => moment.ip = value,
                }
            }
            done
        });
    }

    fn change_float(&mut self, register: FloatRegister, value: [u8; 16]) {
        self.edit_held(|debugger, moment| {
            let done = debugger.edit_context(moment.thread, true, |c| {
                let place = register.place();
                let length = place.len();
                c.floats()[place].copy_from_slice(&value[..length]);
                true
            });
            if done {
                moment.set_float(register, value);
            }
            done
        });
    }

    /// Changes the thread that stopped, and shows it as it is then.
    fn edit_held(&mut self, change: impl FnOnce(&Self, &mut Moment) -> bool) {
        let Some(mut stop) = self.held.take() else { return };
        let mut moment = (*stop.moment).clone();
        if change(self, &mut moment) {
            moment.at = Instant::now();
            self.read_stack(&mut moment);
            stop.moment = Arc::new(moment);
        } else {
            *locked(&self.shared.refused) = Some("the register could not be changed".into());
        }
        self.publish(Flow::Stopped(stop.clone()));
        self.held = Some(stop);
    }

    pub(super) fn set_register(&self, thread: u32, register: usize, value: u64) -> bool {
        self.edit_context(thread, false, |c| c.set(register, value))
    }

    /// Takes a slot for the place where a step ends.
    pub(super) fn until(&mut self, address: u64) -> Result<Arc<Watch>, String> {
        let until = Watch::stop_at(address, 1, Access::Code, self.process.pointer_size());
        {
            let mut wanted = locked(&self.shared.wanted);
            if !self.shared.make_room(&self.process, &wanted, &until) {
                return Err(NO_ROOM.into());
            }
            until.running.store(true, Relaxed);
            wanted.push(until.clone());
        }
        self.settle();
        Ok(until)
    }

    pub(super) fn end_way(&mut self) {
        let until = self.way.take().map(|way| way.until).unwrap_or_default();
        if !until.is_empty() {
            until.iter().for_each(|w| w.running.store(false, Relaxed));
            locked(&self.shared.wanted).retain(|w| !until.iter().any(|u| Arc::ptr_eq(w, u)));
            self.settle();
        }
    }

    /// The thread that a step was for has ended.
    pub(super) fn lost(&mut self, thread: u32) {
        if self.way.as_ref().is_some_and(|way| way.thread == Some(thread)) {
            self.end_way();
            self.publish(Flow::Runs);
        }
    }

    /// Our slots that watch the instruction at an address.
    pub(super) fn code_slots(&self, thread: u32, ip: u64) -> u8 {
        let is_here = |s: &Slot| s.watch.access.is_code() && s.address == ip;
        let slots = self.slots_of(thread);
        let here = slots.iter().enumerate().filter(|(_, slot)| slot.as_ref().is_some_and(is_here));
        here.fold(0, |all, (i, _)| all | 1 << i)
    }

    /// For a thread that stands still at `ip` and is about to go on.
    pub(super) fn set_flags(&mut self, id: u32, ip: u64, trap: bool) {
        // The user has seen this place: it must not stop the game again right away.
        let resume = if self.code_slots(id, ip) != 0 { RESUME } else { 0 };
        let passes = !self.leaves && self.is_planted(ip);
        if passes {
            self.begin_pass(id, ip, trap);
        }
        if trap || passes {
            self.trapped.insert(id);
        } else {
            self.trapped.remove(&id);
        }
        let set = resume | if trap || passes { TRAP } else { 0 };
        self.edit_context(id, false, |c| c.flags(set, TRAP));
    }

    /// The registers of a thread that stands still, with `floats` also those for numbers with a fraction. `change`
    /// says whether they are to be written back: a thread inside Windows must keep what it has.
    fn edit_context(&self, id: u32, floats: bool, change: impl FnOnce(&mut dyn Registers) -> bool) -> bool {
        // One that waits in our handler goes on with what is noted there, not with what it has now.
        if let Some(waiting) = self.waiting.as_ref().filter(|w| w.report.thread == id) {
            let mut bytes = waiting.context.borrow_mut();
            return match self.process.is_64 {
                true => edit_noted::<CONTEXT>(&mut bytes, change),
                false => edit_noted::<WOW64_CONTEXT>(&mut bytes, change),
            };
        }
        let Some(thread) = self.threads.get(&id).map(|t| *t as HANDLE) else { return false };
        unsafe {
            if self.process.is_64 {
                let mut context: Aligned = zeroed();
                let c = &mut context.0;
                c.ContextFlags = CONTEXT_CONTROL_AMD64 | CONTEXT_INTEGER_AMD64;
                if floats {
                    c.ContextFlags |= CONTEXT_FLOATING_POINT_AMD64;
                }
                GetThreadContext(thread, c) != 0 && { !change(c) || SetThreadContext(thread, c) != 0 }
            } else {
                let mut c: WOW64_CONTEXT = zeroed();
                c.ContextFlags = WOW64_CONTEXT_CONTROL | WOW64_CONTEXT_INTEGER;
                if floats {
                    c.ContextFlags |= WOW64_CONTEXT_EXTENDED_REGISTERS;
                }
                Wow64GetThreadContext(thread, &mut c) != 0 && {
                    !change(&mut c) || Wow64SetThreadContext(thread, &c) != 0
                }
            }
        }
    }

    /// Whether a breakpoint is about this moment. When that cannot be told the user has to see it.
    fn holds(&self, watch: &Watch, moment: &Moment) -> bool {
        let Some(condition) = watch.condition() else { return true };
        condition.holds(&*self.process, moment).unwrap_or_else(|e| {
            *locked(&self.shared.problem) = Some(format!("condition {}: {e}", condition.text));
            true
        })
    }

    /// A thread has reported. Returns whether the game stops here.
    pub(super) fn arrive(&mut self, slots: u8, owners: &Slots, mut moment: Moment, came: Came) -> bool {
        let stepped = came == Came::Stepped;
        let is_here = self.is_planted(moment.ip)
            && (came != Came::Reported || slots & self.code_slots(moment.thread, moment.ip) != 0);
        if stepped && self.pushing.remove(&moment.thread).is_some() {
            self.clean_pushed_flags(moment.stack_at());
        }
        let is_hit = slots != 0 || is_here;
        if is_hit {
            self.read_stack(&mut moment);
        }
        let moment = Arc::new(moment);
        let hit = if is_hit { self.hit(slots, owners, &moment, is_here) } else { Vec::new() };
        if self.leaves {
            return false;
        }
        let id = moment.thread;
        let is_until =
            |w: &Arc<Watch>| self.way.as_ref().is_some_and(|way| way.until.iter().any(|until| Arc::ptr_eq(until, w)));
        let foreign = |way: &Way| way.thread.is_some_and(|t| t != id) && way.since.elapsed() < OWN;
        let mut why = None;
        if let Some(watch) =
            hit.iter().find(|w| w.stops && !is_until(w) && !self.is_for_trace(w) && self.holds(w, &moment))
            && !self.way.as_ref().is_some_and(foreign)
        {
            why = Some(match watch.access {
                Access::Code => Why::Breakpoint,
                _ => {
                    let (is_64, counter) = (self.process.is_64, moment.registers[1]);
                    Why::Used(instruction_before(&*self.process, moment.ip, is_64, counter).map(|found| found.0))
                }
            });
        }
        let is_until_here = hit.iter().any(is_until);
        let was_recording = self.is_recording();
        if let Some(trap) = self.trace_arrived(&moment, &hit, stepped)
            && (why.is_none() || !was_recording)
        {
            self.publish(Flow::Runs);
            self.set_flags(id, moment.ip, trap);
            return false;
        }
        let is_there = self.way.as_ref().is_some_and(|way| {
            // Any report will do for a pause: at a breakpoint in the code the mark in the flags gets lost.
            way.is_pause
                || way.thread.is_none_or(|t| t == id)
                    && (is_until_here && moment.stack_at() >= way.above || stepped && way.until.is_empty())
        });
        if why.is_none() && is_there {
            let is_pause = self.way.as_ref().is_some_and(|way| way.is_pause);
            let out = self.way.as_ref().map_or(Out::No, |way| way.out);
            self.end_way();
            if out == Out::Goes {
                match self.set_off(id, &moment, true, out) {
                    Ok(trap) => {
                        self.set_flags(id, moment.ip, trap);
                        return false;
                    }
                    Err(problem) => *locked(&self.shared.refused) = Some(problem),
                }
            }
            why = Some(if is_pause { Why::Pause } else { Why::Step });
        }
        let Some(why) = why else { return false };
        self.end_way();
        if self.is_recording() {
            self.end_trace(End::Stopped);
        }
        // Whatever it was to do next, it stops here first.
        self.pushing.remove(&moment.thread);
        let mut moment = Moment { is_before: true, ..(*moment).clone() };
        if !is_hit {
            self.read_stack(&mut moment);
        }
        static STOPS: AtomicU64 = AtomicU64::new(0);
        let id = STOPS.fetch_add(1, Relaxed) + 1;
        let stop = Stop { id, why, moment: Arc::new(moment) };
        self.held = Some(stop.clone());
        self.publish(Flow::Stopped(stop));
        true
    }

    /// Flags that the game put on its stack during a step have our own mark in them.
    pub(super) fn clean_pushed_flags(&self, top: u64) {
        let mut raw = [0; 2];
        if self.process.read(top, &mut raw) {
            raw[1] &= !1;
            let _ = self.process.write(top, &raw);
        }
    }
}
