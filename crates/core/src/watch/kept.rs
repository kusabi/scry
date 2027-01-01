//! While a program handles an exception, Windows keeps the places that the processor watches in that thread, and puts
//! them back once it goes on. What we set meanwhile is gone then, and what we took out is back. So the threads are
//! looked at again and again.

use super::stop::TRAP;
use super::*;

/// How long after a change a handler may still put the old places back.
const FRESH: Duration = Duration::from_secs(1);
const SOON: Duration = Duration::from_millis(20);
/// The code segment of 64-bit code.
const SIDE_64: u16 = 0x33;
/// What is read of a stack at once. A handler rarely has more on it.
const MOST_STACK: u64 = 4 << 20;

/// Among the flags of an exception: it comes from the program, not from the processor.
const RAISED: u32 = 0x80;

impl Debugger<'_> {
    /// Sets the slots again in threads that have lost them.
    pub(super) fn keep_slots(&mut self) {
        if self.touched == 0 {
            return;
        }
        let is_fresh = self.changed.is_some_and(|at| at.elapsed() < FRESH);
        let pace = if is_fresh || self.leaves { SOON } else { FRESH };
        if self.compared.is_some_and(|at| at.elapsed() < pace) {
            return;
        }
        for id in self.threads.keys().copied().collect::<Vec<_>>() {
            self.keep_thread(id);
        }
        self.compared = Some(Instant::now());
    }

    /// The same for one.
    pub(super) fn keep_thread(&mut self, id: u32) {
        let Some(thread) = self.threads.get(&id).map(|t| *t as HANDLE) else { return };
        if self.touched == 0 || self.has_slots(thread, id) || unsafe { SuspendThread(thread) } == u32::MAX {
            return;
        }
        let slots = self.slots.clone();
        self.arm_held(thread, id, &slots, self.touched);
        self.set_again.insert(id, Instant::now());
        unsafe { ResumeThread(thread) };
    }

    /// A thread has failed at an instruction with other slots than it should have, and those are kept by now. So it
    /// gets the right ones and does the same again. Returns whether it does.
    pub(super) fn fails_again(&mut self, thread: HANDLE, id: u32, what: &EXCEPTION_RECORD) -> bool {
        // Only what the processor itself says, each time again. What a program raises goes on after that, and a guarded
        // page says it once.
        let code = what.ExceptionCode;
        let is_lasting = [
            EXCEPTION_ILLEGAL_INSTRUCTION,
            EXCEPTION_PRIV_INSTRUCTION,
            EXCEPTION_ACCESS_VIOLATION,
            EXCEPTION_INT_DIVIDE_BY_ZERO,
        ]
        .contains(&code);
        if !is_lasting || what.ExceptionFlags & RAISED != 0 || self.touched == 0 || self.has_slots(thread, id) {
            return false;
        }
        let slots = self.slots.clone();
        self.arm_held(thread, id, &slots, self.touched);
        self.has_slots(thread, id)
    }

    /// Only a look, so the thread need not stand still: one that is wrong about it is set once more.
    fn has_slots(&self, thread: HANDLE, id: u32) -> bool {
        let slots = self.slots_of(id);
        let none = Slots::default();
        let slots = if self.hidden.contains_key(&id) { &none } else { &*slots };
        let (places, control) = unsafe {
            if self.process.is_64 {
                let mut context: Aligned = zeroed();
                let c = &mut context.0;
                c.ContextFlags = DEBUG_64;
                if GetThreadContext(thread, c) == 0 {
                    return true;
                }
                ([c.Dr0, c.Dr1, c.Dr2, c.Dr3], c.Dr7)
            } else {
                let mut c: WOW64_CONTEXT = zeroed();
                c.ContextFlags = DEBUG_32;
                if Wow64GetThreadContext(thread, &mut c) == 0 {
                    return true;
                }
                ([c.Dr0, c.Dr1, c.Dr2, c.Dr3].map(u64::from), c.Dr7 as u64)
            }
        };
        let is_there = |(i, slot): (usize, &Option<Slot>)| slot.as_ref().is_none_or(|s| places[i] == s.address);
        // Bit 10 always reads as set once anything is.
        let differs = (self.control(slots, control) ^ control) & !(1 << 10);
        slots.iter().enumerate().all(is_there) && differs == 0
    }

    /// A thread is no longer to report after its next instruction. But where that failed, Windows has noted the
    /// registers for the program before we heard of it, our mark with them, and it comes back once the program has
    /// dealt with it. With us gone, the program would end on the report.
    pub(super) fn owe_step(&mut self, id: u32) {
        self.owed.insert(id, Instant::now());
        self.looked_back = None;
    }

    /// Takes such marks out of what Windows has noted.
    pub(super) fn take_back_steps(&mut self) {
        if self.owed.is_empty() || self.looked_back.is_some_and(|at| at.elapsed() < Duration::from_millis(5)) {
            return;
        }
        self.looked_back = Some(Instant::now());
        for id in self.owed.keys().copied().collect::<Vec<_>>() {
            let Some(thread) = self.threads.get(&id).map(|t| *t as HANDLE) else {
                self.owed.remove(&id);
                continue;
            };
            // Is it to report again, or does it wait for an answer of ours, then its mark is a new one.
            let is_busy = self.trapped.contains(&id) || self.waiting.as_ref().is_some_and(|w| w.report.thread == id);
            if is_busy || unsafe { SuspendThread(thread) } == u32::MAX {
                continue;
            }
            // By now it may have them back, and be about to run its next instruction.
            if self.clean_stack(thread, TRAP) || self.take_mark(thread) {
                self.owed.remove(&id);
            }
            unsafe { ResumeThread(thread) };
        }
    }

    /// Takes the mark out of the registers of a thread that stands still. Returns whether it was there.
    pub(super) fn take_mark(&self, thread: HANDLE) -> bool {
        unsafe {
            if self.process.is_64 {
                let mut context: Aligned = zeroed();
                let c = &mut context.0;
                c.ContextFlags = CONTEXT_CONTROL_AMD64;
                let is_there = GetThreadContext(thread, c) != 0 && c.EFlags & TRAP != 0;
                c.EFlags &= !TRAP;
                is_there && SetThreadContext(thread, c) != 0
            } else {
                let mut c: WOW64_CONTEXT = zeroed();
                c.ContextFlags = WOW64_CONTEXT_CONTROL;
                let is_there = Wow64GetThreadContext(thread, &mut c) != 0 && c.EFlags & TRAP != 0;
                c.EFlags &= !TRAP;
                is_there && Wow64SetThreadContext(thread, &c) != 0
            }
        }
    }

    /// Whether a thread may be about to report something of ours. After a while it is not: it has dealt with what
    /// failed in another way, without what Windows noted.
    pub(super) fn is_awaited(&self) -> bool {
        !self.pending.is_empty() || self.owed.values().any(|since| since.elapsed() < FRESH)
    }

    /// Nothing of ours is left in any thread, and none has met one of our places without saying so yet. What is found
    /// is taken out, so that it is clean the next time.
    pub(super) fn is_clean(&mut self) -> bool {
        if self.touched == 0 {
            return !self.is_awaited();
        }
        let (mut is_clean, slots) = (true, self.slots.clone());
        for (id, thread) in self.threads.clone() {
            let thread = thread as HANDLE;
            if self.hidden.contains_key(&id) || unsafe { SuspendThread(thread) } == u32::MAX {
                continue;
            }
            self.arm_held(thread, id, &slots, self.touched);
            is_clean &= !self.clean_stack(thread, 0);
            unsafe { ResumeThread(thread) };
        }
        is_clean && !self.is_awaited()
    }

    /// While a program handles an exception, and while a new thread is made ready, Windows has the registers of the
    /// thread on its stack, and loads them from there when it goes on. With us gone, the game would end on a place of
    /// ours that comes back that way, so it is taken out there. The same with these `marks` among the flags.
    /// Returns whether something was found. The thread stands still.
    fn clean_stack(&self, thread: HANDLE, marks: u32) -> bool {
        let mut native: Aligned = unsafe { zeroed() };
        native.0.ContextFlags = CONTEXT_CONTROL_AMD64;
        let is_native = unsafe { GetThreadContext(thread, &mut native.0) } != 0;
        if self.process.is_64 {
            return is_native && self.clean_stack_at(native.0.Rsp, true, marks);
        }
        // A 32-bit program is on a stack of its own while it is on Windows' 64-bit side, which begins with this.
        let mut c: WOW64_CONTEXT = unsafe { zeroed() };
        c.ContextFlags = WOW64_CONTEXT_CONTROL;
        let found =
            unsafe { Wow64GetThreadContext(thread, &mut c) } != 0 && self.clean_stack_at(c.Esp as u64, false, marks);
        is_native && native.0.SegCs == SIDE_64 && self.clean_stack_at(native.0.Rsp, true, marks) || found
    }

    /// A wrong guess would spoil what the program has on its stack, and a place is often there as a plain address. So
    /// a record only counts with all in it that is always the same: its flags and its segments.
    fn clean_stack_at(&self, top: u64, is_64: bool, marks: u32) -> bool {
        let layout = if is_64 { &RECORD_64 } else { &RECORD_32 };
        let Some(pages) = self.process.pages(top) else { return false };
        let length = (pages.base + pages.size - top).min(MOST_STACK) as usize;
        let Some(stack) = self.process.read_vec(top, length) else { return false };
        let mut found = false;
        for start in (0..length.saturating_sub(layout.length)).step_by(4) {
            let record = &stack[start..start + layout.length];
            let number = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| record[at + i]));
            let selector = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
            let flags = number(layout.flags);
            if flags & layout.kind != layout.kind
                || flags & !(layout.kind | 0xff) & 0x07ff_ffff != 0
                || selector(layout.code.0) != layout.code.1
                || selector(layout.stack.0) != layout.stack.1
            {
                continue;
            }
            let eflags = number(layout.eflags);
            if eflags & marks != 0 {
                let at = top + (start + layout.eflags) as u64;
                found |= self.process.write(at, &(eflags & !marks).to_le_bytes()).is_ok();
            }
            let address = |at: usize| match is_64 {
                true => number(at) as u64 | (number(at + 4) as u64) << 32,
                false => number(at) as u64,
            };
            let size = if is_64 { 8 } else { 4 };
            let old = number(layout.places + 5 * size);
            let is_ours =
                |i: &usize| old & 0b11 << (2 * i) != 0 && self.placed.contains(&address(layout.places + i * size));
            let new = (0..SLOTS).filter(is_ours).fold(old, |control, i| control & !(0b11 << (2 * i)));
            if new != old {
                let at = top + (start + layout.places + 5 * size) as u64;
                found |= self.process.write(at, &new.to_le_bytes()).is_ok();
            }
        }
        found
    }
}

/// Where things are in the registers as Windows keeps them, `CONTEXT` and `WOW64_CONTEXT`.
struct Record {
    length: usize,
    flags: usize,
    /// In the flags: what kind it is, and that debug registers are in it. Others are not loaded from it.
    kind: u32,
    /// Selectors that all programs have: where, and which.
    code: (usize, u16),
    stack: (usize, u16),
    /// The flags of the processor.
    eflags: usize,
    /// Debug registers 0 to 3, 6 and 7, one after the other.
    places: usize,
}

const RECORD_64: Record = Record {
    length: std::mem::offset_of!(CONTEXT, Rax),
    flags: std::mem::offset_of!(CONTEXT, ContextFlags),
    kind: DEBUG_64,
    code: (std::mem::offset_of!(CONTEXT, SegCs), SIDE_64),
    stack: (std::mem::offset_of!(CONTEXT, SegSs), 0x2b),
    eflags: std::mem::offset_of!(CONTEXT, EFlags),
    places: std::mem::offset_of!(CONTEXT, Dr0),
};

const RECORD_32: Record = Record {
    length: std::mem::offset_of!(WOW64_CONTEXT, ExtendedRegisters),
    flags: std::mem::offset_of!(WOW64_CONTEXT, ContextFlags),
    kind: DEBUG_32,
    code: (std::mem::offset_of!(WOW64_CONTEXT, SegCs), 0x23),
    stack: (std::mem::offset_of!(WOW64_CONTEXT, SegSs), 0x2b),
    eflags: std::mem::offset_of!(WOW64_CONTEXT, EFlags),
    places: std::mem::offset_of!(WOW64_CONTEXT, Dr0),
};
