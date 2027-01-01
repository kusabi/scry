//! Watches, breakpoints, and what the program stands with while it is stopped.

use crate::hints::{Hints, MOST_WORDS};
use crate::rows::{location, value_at};
use crate::{Engine, PAGE, code, process, registers};
use scry_core::Memory;
use scry_core::calls::calls;
use scry_core::moment::{Moment, operand};
use scry_core::process::Process;
use scry_core::watch::{Access as CoreAccess, Flow, Step};
use scry_protocol::{
    Access, Address, BreakKind, FrameRow, OperandRow, ReachedRow, RegistersView, Reply, Request, StepKind, TouchView,
};
use scry_session::{Action, Session};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The debugger is asked every few hundredths of a second: longer than this it has other trouble.
const PATIENCE: Duration = Duration::from_millis(500);

fn stopped(session: &Session) -> Result<Arc<Moment>, String> {
    match session.flow() {
        Flow::Stopped(stop) => Ok(stop.moment),
        _ => Err("the program is not stopped".into()),
    }
}

pub fn registers_of(session: &Session, process: &Process, moment: &Moment) -> RegistersView {
    let mut view = registers::view(moment, process.is_64);
    Hints::new(process, session, moment.stack_at()).registers(&mut view, &moment.registers);
    view
}

/// The calls that led to a moment, the latest first. The first row is where the thread stands.
fn frames(session: &Session, process: &Process, moment: &Moment, most: usize) -> Vec<FrameRow> {
    let row = |at: u64, sp: u64, exact: bool| FrameRow {
        address: Address(at),
        location: location(session, at),
        name: code::name_of(session, at),
        sp: Address(sp),
        exact,
    };
    let is_code = |at: u64| process.is_code(at);
    let found = calls(process, &session.modules, process.is_64, moment, is_code);
    // Above the return address: the pointer as it is once the call is over.
    let over = |offset: usize| moment.stack_at() + (offset + process.pointer_size()) as u64;
    let above = found.iter().map(|c| row(c.returns_to, over(c.offset), c.is_certain));
    std::iter::once(row(moment.ip, moment.stack_at(), true)).chain(above).take(most).collect()
}

fn breakpoint_id(session: &Session, address: u64, access: CoreAccess) -> Result<u64, String> {
    let found = session.breakpoints.all.iter().find(|b| b.watch.address == address && b.watch.access == access);
    found.map(|b| b.id).ok_or_else(|| "the breakpoint was not added".into())
}

impl Engine {
    /// Answers once the debugger has done what was asked, so that the next request finds it done.
    pub(crate) fn stop_request(&self, request: Request) -> Result<Reply, String> {
        let is_step = matches!(request, Request::Step { .. } | Request::RunTo { .. });
        let reply = self.ask_debugger(request)?;
        let is_done = |session: &Session| {
            // What stands still cannot miss anything, and a step is over once it stands again.
            let stands = is_step || stopped(session).is_ok();
            session.watches.watcher().is_none_or(|w| w.has_obeyed() && (stands || w.is_settled()))
        };
        let start = Instant::now();
        while !is_done(&self.session()) && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(reply)
    }

    fn ask_debugger(&self, request: Request) -> Result<Reply, String> {
        let mut session = self.session();
        let session = &mut *session;
        let process = process(session)?;
        use Request as R;
        match request {
            R::Watch { address, size, access } => {
                let access = match access {
                    Access::Write => CoreAccess::Writes,
                    Access::Read => CoreAccess::Reads,
                    Access::ReadOrWrite => CoreAccess::Any,
                    Access::Callers => CoreAccess::Callers,
                };
                if access == CoreAccess::Callers {
                    let start = session.function_start(address.0).or(Some(address.0));
                    session.apply(Action::WatchCallers { line: address.0, start })?;
                } else {
                    let name = crate::rows::module_offset(session, address.0);
                    session.apply(Action::Watch { address: address.0, size: size as usize, access, name })?;
                }
                return Ok(Reply::Watch(session.watches.latest.ok_or("the watch did not start")?));
            }
            R::Collect { address } => {
                let name = crate::rows::module_offset(session, address.0);
                session.apply(Action::Watch { address: address.0, size: 1, access: CoreAccess::Code, name })?;
                return Ok(Reply::Watch(session.watches.latest.ok_or("the watch did not start")?));
            }
            R::Reached { watch, rows } => {
                let watch = session.watches.find(watch).ok_or("there is no such watch")?.watch.clone();
                let size = operand(&*process, watch.address, process.is_64).map_or(1, |o| o.size);
                let mut hits = watch.hits();
                hits.sort_by_key(|h| std::cmp::Reverse(h.count));
                let row = |hit: scry_core::watch::Hit| ReachedRow {
                    address: Address(hit.address),
                    location: location(session, hit.address),
                    size: size as u64,
                    read: hit.does.reads,
                    written: hit.does.writes,
                    value: value_at(session, hit.address, size),
                    count: hit.count,
                };
                let rows = hits.into_iter().skip(rows.from).take(rows.count.min(PAGE)).map(row);
                return Ok(Reply::Reached(rows.collect()));
            }
            R::Touch { watch, next } => {
                let watch = session.watches.find(watch).ok_or("there is no such watch")?.watch.clone();
                let hits = watch.hits();
                let hit = if watch.access == CoreAccess::Code {
                    hits.iter().max_by_key(|h| h.last.at)
                } else {
                    hits.iter().find(|h| h.address == next.0)
                };
                let hit = hit.ok_or("it has not been there yet")?;
                let size = match watch.access {
                    CoreAccess::Code => operand(&*process, watch.address, process.is_64).map_or(1, |o| o.size),
                    _ => watch.size(),
                };
                let place = match watch.access {
                    CoreAccess::Code => Some(hit.address),
                    CoreAccess::Callers => None,
                    _ => Some(watch.address),
                };
                let used = place.map(|at| OperandRow {
                    address: Address(at),
                    location: location(session, at),
                    size: size as u64,
                    read: hit.does.reads,
                    written: hit.does.writes,
                    value: value_at(session, at, size),
                });
                let hints = Hints::new(&process, session, hit.last.stack_at());
                let view = TouchView {
                    registers: registers_of(session, &process, &hit.last),
                    frames: frames(session, &process, &hit.last, MOST_WORDS),
                    words: hints.words(&hit.last.stack),
                    operands: used.into_iter().collect(),
                };
                return Ok(Reply::Touch(view));
            }
            R::StopWatch { id } => session.apply(Action::StopWatch(id))?,
            R::ResumeWatch { id } => session.apply(Action::ResumeWatch(id))?,
            R::RemoveWatch { id } => session.apply(Action::RemoveWatch(id))?,

            R::AddBreakpoint { address: Address(address), size, kind, condition } => {
                let access = match kind {
                    BreakKind::Code => CoreAccess::Code,
                    BreakKind::Written => CoreAccess::Writes,
                    BreakKind::Accessed => CoreAccess::Any,
                };
                // Read first: one that stops always, for a mistake in the text, is not what was asked for.
                let condition = condition.unwrap_or_default();
                session.condition(&condition)?;
                session.apply(Action::AddBreakpoint { address, size: size as usize, access, condition })?;
                return Ok(Reply::Breakpoint(breakpoint_id(session, address, access)?));
            }
            R::SetCondition { id, condition } => {
                session.apply(Action::SetCondition { id, text: condition.unwrap_or_default() })?;
            }
            R::CheckCondition { condition } => {
                session.condition(&condition)?;
            }
            R::SetBreakpoint { id, enabled } => session.apply(Action::TurnBreakpoint { id, on: enabled })?,
            R::RemoveBreakpoint { id } => session.apply(Action::RemoveBreakpoint(id))?,
            R::Pause => session.apply(Action::Pause)?,
            R::Continue => session.apply(Action::Continue)?,
            R::Step { kind } => session.apply(Action::Step(match kind {
                StepKind::Into => Step::Into,
                StepKind::Over => Step::Over,
                StepKind::Out => Step::Out,
            }))?,
            R::RunTo { address } => session.apply(Action::RunTo(address.0))?,
            R::SetRegister { name, value } => session.apply(registers::change(&name, &value, process.is_64)?)?,
            R::SetNextLine { address } => {
                session.apply(Action::SetRegister { register: scry_core::watch::INSTRUCTION, value: address.0 })?;
            }
            R::Registers => {
                let moment = stopped(session)?;
                return Ok(Reply::Registers(registers_of(session, &process, &moment)));
            }
            R::Stack { count } => {
                let moment = stopped(session)?;
                return Ok(Reply::Stack(frames(session, &process, &moment, count.min(MOST_WORDS))));
            }
            R::StackWords { count } => {
                let moment = stopped(session)?;
                let wanted = count.min(MOST_WORDS) * process.pointer_size();
                let mut copy = vec![0; wanted];
                let failed = process.read_parts(moment.stack_at(), &mut copy);
                copy.truncate(failed.first().map_or(wanted, |f| f.start));
                let hints = Hints::new(&process, session, moment.stack_at());
                return Ok(Reply::StackWords(hints.words(&copy)));
            }
            _ => return Err("nobody knows this request".into()),
        }
        Ok(Reply::Done)
    }
}
