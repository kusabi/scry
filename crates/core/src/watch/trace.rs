//! Records what a thread does from an instruction on, see [`crate::trace`]. Step follows step in here, in the
//! thread of the debugger: a round trip to the window for each would take minutes.
//!
//! The other threads of the game run on. Held, one of them may have what the traced thread waits for, and that would
//! wait for ever. The price is that they may change what it reads, as they always may.

use super::*;
use crate::calls::calls;
use crate::moment::call_before;
use crate::trace::{Area, End, Plan, Trace};
use iced_x86::{FlowControl, Instruction};

/// A trace that waits for its first line, or is under way.
pub(super) struct Tracing {
    trace: Arc<Trace>,
    /// Stops at the first line. If it has a place of the processor, the trace keeps that for its own ends.
    start: Arc<Watch>,
    run: Option<Run>,
}

struct Run {
    thread: u32,
    began: Instant,
    /// Not step by step now: it reports when it gets to an address, with its stack at least there.
    away: Option<(u64, u64)>,
    /// That address as a breakpoint in the code, when the processor has no place for it.
    planted: Option<Arc<Watch>>,
    /// Where on the stack the return address of each call is that the thread is in.
    frames: Vec<u64>,
    /// How many functions it has returned from that it was in at the start.
    left: i32,
    last: Last,
    area: Area,
    /// Another module was loaded.
    is_stale: bool,
}

/// The instruction before.
#[derive(Clone, Copy)]
struct Last {
    flow: FlowControl,
    next: u64,
    stack: u64,
}

/// What the traced thread does next: report after one instruction, or not.
type Next = Result<bool, End>;

impl Watcher {
    /// Records what a thread does, once one gets to where the plan starts. A stopped game goes on. An earlier trace
    /// ends.
    pub fn trace(&self, plan: Plan) -> Result<Arc<Trace>, String> {
        let trace = Arc::new(Trace::new(plan, self.process.is_64));
        *locked(&self.shared.trace) = Some(trace.clone());
        self.tell(stop::Command::Trace(trace.clone()), Flow::Runs);
        match self.is_running() {
            true => Ok(trace),
            false => {
                trace.finish(End::GameEnded);
                Err("the game has ended".into())
            }
        }
    }

    /// Whether some threads of the game cannot be seen.
    pub fn hides(&self) -> bool {
        self.shared.hides.load(Relaxed)
    }
}

impl Shared {
    pub(super) fn is_tracing(&self) -> bool {
        locked(&self.trace).as_ref().is_some_and(|trace| !trace.is_done())
    }

    /// The debugger has ended.
    pub(super) fn end_trace(&self) {
        if let Some(trace) = &*locked(&self.trace) {
            trace.finish(if self.stop.load(Relaxed) { End::LetGo } else { End::GameEnded });
        }
    }
}

impl Debugger<'_> {
    /// Returns whether the thread that is stopped has to report after its next instruction.
    pub(super) fn begin_trace(&mut self, trace: Arc<Trace>, held: Option<&Moment>) -> bool {
        self.end_trace(End::Cancelled);
        let start = match self.until(trace.plan.from) {
            Ok(start) => start,
            Err(problem) => {
                trace.finish(End::Failed(problem));
                return false;
            }
        };
        self.tracing = Some(Tracing { trace, start, run: None });
        // Stopped right there: the game would only get there again the next time.
        match held.filter(|held| self.starts_trace(held)) {
            Some(held) => self.on_trace(held),
            None => false,
        }
    }

    fn starts_trace(&self, moment: &Moment) -> bool {
        let Some(Tracing { trace, run: None, .. }) = &self.tracing else { return false };
        let condition = trace.plan.start_if.as_ref();
        trace.plan.from == moment.ip
            && condition.is_none_or(|condition| {
                condition.holds(&*self.process, moment).unwrap_or_else(|e| {
                    *locked(&self.shared.problem) = Some(format!("condition {}: {e}", condition.text));
                    true
                })
            })
    }

    /// A thread has reported. None when that has nothing to do with the trace.
    /// Otherwise whether it has to report again after its next instruction.
    pub(super) fn trace_arrived(&mut self, moment: &Moment, hit: &[Arc<Watch>], stepped: bool) -> Option<bool> {
        let Tracing { start, run, .. } = self.tracing.as_ref()?;
        let is_ours = match run {
            None => hit.iter().any(|w| Arc::ptr_eq(w, start)) && self.starts_trace(moment),
            Some(run) if run.thread != moment.thread => false,
            Some(Run { away: Some((at, above)), .. }) => moment.ip == *at && moment.stack_at() >= *above,
            Some(_) => stepped,
        };
        is_ours.then(|| self.on_trace(moment))
    }

    /// Whether a watch is only there for the trace, so that the game does not stop at it.
    pub(super) fn is_for_trace(&self, watch: &Arc<Watch>) -> bool {
        self.tracing.as_ref().is_some_and(|t| {
            let planted = t.run.as_ref().and_then(|run| run.planted.as_ref());
            Arc::ptr_eq(&t.start, watch) || planted.is_some_and(|w| Arc::ptr_eq(w, watch))
        })
    }

    pub(super) fn is_recording(&self) -> bool {
        self.tracing.as_ref().is_some_and(|t| t.run.is_some())
    }

    /// The traced thread stands before an instruction that it has not been seen at yet.
    fn on_trace(&mut self, moment: &Moment) -> bool {
        // On its own meanwhile, as what follows changes places of the processor and the code.
        let Some(mut tracing) = self.tracing.take() else { return false };
        if tracing.run.is_none() {
            // A step that is under way would have the thread do something else.
            self.end_way();
            tracing.trace.begin(moment);
            tracing.run = Some(self.first_run(&tracing, moment));
            self.keep_place(&tracing.start);
        }
        let next = match &mut tracing.run {
            Some(run) => self.next_line(&tracing.trace, &tracing.start, run, moment),
            None => Ok(false),
        };
        self.tracing = Some(tracing);
        next.unwrap_or_else(|end| {
            self.end_trace(end);
            false
        })
    }

    fn first_run(&self, tracing: &Tracing, moment: &Moment) -> Run {
        let modules = self.process.modules().unwrap_or_default();
        Run {
            thread: moment.thread,
            began: Instant::now(),
            away: None,
            planted: None,
            frames: Vec::new(),
            left: 0,
            last: Last { flow: FlowControl::Next, next: 0, stack: moment.stack_at() },
            area: Area::new(&tracing.trace.plan, modules),
            is_stale: false,
        }
    }

    /// The first line was reached. Nobody else is to report there from now on: that would hold up the game.
    fn keep_place(&mut self, start: &Arc<Watch>) {
        if start.is_in_code() {
            // Wanted no more, so it leaves the code again.
            start.running.store(false, Relaxed);
            locked(&self.shared.wanted).retain(|w| !Arc::ptr_eq(w, start));
            return self.settle();
        }
        let old = self.slots.clone();
        for slot in self.slots.iter_mut().flatten().filter(|slot| Arc::ptr_eq(&slot.watch, start)) {
            // No code is there.
            slot.address = 0;
        }
        self.arm_all(&old, self.touched);
    }

    fn next_line(&mut self, trace: &Trace, start: &Arc<Watch>, run: &mut Run, moment: &Moment) -> Next {
        let plan = &trace.plan;
        run.away = None;
        if let Some(planted) = run.planted.take() {
            planted.running.store(false, Relaxed);
            locked(&self.shared.wanted).retain(|w| !Arc::ptr_eq(w, &planted));
            self.settle();
        }
        trace.end_line(&*self.process);
        if run.began.elapsed() > plan.time {
            return Err(End::Time);
        }
        if std::mem::take(&mut run.is_stale) {
            run.area.renew(self.process.modules().unwrap_or_default());
        }
        run.follow(moment, self.process.pointer_size() as u64);
        if run.area.is_outside(moment.ip) {
            let (at, above) = self.way_back(run, moment).ok_or(End::Left)?;
            if at != run.last.next && run.frames.is_empty() {
                // That ends the function it was in.
                run.left += 1;
            }
            return self.go_away(start, run, at, above);
        }
        if trace.count() >= plan.most {
            return Err(End::Full);
        }
        let depth = run.frames.len() as i32 - run.left;
        let Some(i) = trace.add(&*self.process, moment, depth) else {
            return Err(End::Failed(format!("there is no code at {:X}", moment.ip)));
        };
        if plan.until == Some(moment.ip) {
            return Err(End::There);
        }
        if let Some(condition) = &plan.until_if {
            match condition.holds(&*self.process, moment) {
                Ok(false) => {}
                Ok(true) => return Err(End::There),
                Err(e) => return Err(End::Failed(format!("condition {}: {e}", condition.text))),
            }
        }
        run.last = Last { flow: i.flow_control(), next: i.next_ip(), stack: moment.stack_at() };
        // One that repeats itself is one line, however often it does.
        let over = !plan.into_calls || !is_call(&i);
        if let Some((at, above)) = self.beyond(&i, moment, over) {
            return self.go_away(start, run, at, above);
        }
        self.pushes(moment, Some(&i));
        Ok(true)
    }

    /// Lets the thread run up to an address. Only that thread reports there.
    fn go_away(&mut self, start: &Arc<Watch>, run: &mut Run, at: u64, above: u64) -> Next {
        run.away = Some((at, above));
        if start.is_in_code() {
            run.planted = Some(self.until(at).map_err(End::Failed)?);
        } else if self.trace_place != Some((run.thread, at)) {
            self.trace_place = Some((run.thread, at));
            self.placed.insert(at);
            if let Some(handle) = self.threads.get(&run.thread) {
                self.arm(*handle as HANDLE, run.thread, None);
            }
        }
        Ok(false)
    }

    /// Where the thread comes back to code that is recorded, and where its stack is by then.
    fn way_back(&self, run: &mut Run, moment: &Moment) -> Option<(u64, u64)> {
        let size = self.process.pointer_size();
        if run.last.flow != FlowControl::Return {
            // Called, or jumped to right from the start of a function: what is on top of the stack is the way back.
            let mut raw = [0; 8];
            let top = moment.stack_at();
            if self.process.read(top, &mut raw[..size]) {
                let back = u64::from_le_bytes(raw);
                let is_return =
                    back == run.last.next || call_before(&*self.process, back, self.process.is_64).is_some();
                if is_return && !run.area.is_outside(back) {
                    return Some((back, top + size as u64));
                }
            }
        }
        // Further out, as when Windows called the game.
        let mut moment = moment.clone();
        self.read_stack(&mut moment);
        let regions = self.process.regions();
        let is_code = |at: u64| regions.iter().any(|r| r.executable && at >= r.base && at - r.base < r.size);
        let calls = calls(&*self.process, run.area.modules(), self.process.is_64, &moment, is_code);
        let mut certain = calls.iter().take_while(|call| call.is_certain);
        let call = certain.find(|call| !run.area.is_outside(call.returns_to))?;
        Some((call.returns_to, moment.stack_at() + (call.offset + size) as u64))
    }

    /// Nothing more is recorded. The thread runs on: a report that it still owes us is taken and forgotten.
    pub(super) fn end_trace(&mut self, end: End) {
        let Some(tracing) = self.tracing.take() else { return };
        self.trace_place = None;
        let planted = tracing.run.and_then(|run| run.planted);
        for watch in planted.iter().chain([&tracing.start]) {
            watch.running.store(false, Relaxed);
            locked(&self.shared.wanted).retain(|w| !Arc::ptr_eq(w, watch));
        }
        self.settle();
        tracing.trace.finish(end);
    }

    /// Ends the trace in time, also when its thread waits for something.
    pub(super) fn tend_trace(&mut self) {
        let Some(tracing) = &self.tracing else { return };
        let is_late = tracing.run.as_ref().is_some_and(|run| run.began.elapsed() > tracing.trace.plan.time);
        if tracing.trace.is_cancelled.load(Relaxed) {
            self.end_trace(End::Cancelled);
        } else if is_late {
            self.end_trace(End::Time);
        }
    }

    pub(super) fn trace_modules_changed(&mut self) {
        if let Some(run) = self.tracing.as_mut().and_then(|t| t.run.as_mut()) {
            run.is_stale = true;
        }
    }

    /// The instruction failed, and Windows is about to tell the game.
    pub(super) fn trace_raised(&mut self, thread: u32, code: i32, at: u64) {
        let run = self.tracing.as_ref().and_then(|t| t.run.as_ref());
        // Inside a call that is not recorded it is often a matter of course.
        if run.is_some_and(|run| run.thread == thread && run.away.is_none()) {
            self.end_trace(End::Raised(code as u32));
            self.set_flags(thread, at, false);
            self.owe_step(thread);
        }
    }

    /// The traced thread has ended.
    pub(super) fn trace_lost(&mut self, thread: u32) {
        if self.tracing.as_ref().and_then(|t| t.run.as_ref()).is_some_and(|run| run.thread == thread) {
            self.end_trace(End::ThreadEnded);
        }
    }

    /// The place of the processor that the trace keeps, as it is for one thread: where that is to report.
    pub(super) fn slots_of(&self, thread: u32) -> std::borrow::Cow<'_, Slots> {
        use std::borrow::Cow;
        let Some((_, at)) = self.trace_place.filter(|place| place.0 == thread) else {
            return Cow::Borrowed(&self.slots);
        };
        let mut slots = self.slots.clone();
        // No other slot is at 0.
        if let Some(slot) = slots.iter_mut().flatten().find(|slot| slot.address == 0) {
            slot.address = at;
        }
        Cow::Owned(slots)
    }
}

fn is_call(i: &Instruction) -> bool {
    matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall)
}

impl Run {
    /// Which calls the thread is in now.
    fn follow(&mut self, moment: &Moment, pointer_size: u64) {
        let (stack, last) = (moment.stack_at(), self.last);
        let was_empty = self.frames.is_empty();
        while self.frames.last().is_some_and(|frame| stack > *frame) {
            self.frames.pop();
        }
        match last.flow {
            FlowControl::Call | FlowControl::IndirectCall
                if moment.ip != last.next && stack == last.stack.wrapping_sub(pointer_size) =>
            {
                self.frames.push(stack);
            }
            FlowControl::Return if was_empty && stack > last.stack => self.left += 1,
            _ => {}
        }
        self.last.stack = stack;
    }
}
