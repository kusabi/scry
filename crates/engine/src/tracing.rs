//! What a thread of the program did, as clients see it.

use crate::code::plain_line;
use crate::rows::module_offset;
use crate::stopping::registers_of;
use crate::{Engine, PAGE, process};
use scry_core::condition::Condition;
use scry_core::trace::{End, Query, State, Trace, TraceWish, Used};
use scry_protocol::{Address, Reply, Request, TraceDo, TraceRow, TraceView};
use scry_session::{Action, Session};
use std::collections::HashSet;
use std::sync::Arc;

const MOST_FOUND: usize = 10_000;

fn ending(end: &End, trace: &Trace) -> String {
    match end {
        End::Full => format!("Ended after {} lines, as asked for.", trace.plan.most),
        End::Time => format!("Ended after {} seconds, as asked for.", trace.plan.time.as_secs()),
        End::There => "Ended where it was to stop.".into(),
        End::Cancelled => "Stopped by you.".into(),
        End::Stopped => "Ended as the program stopped: at a breakpoint, or by Pause.".into(),
        End::Left => "Ended as the function returned to code that is not recorded, and nothing says where that leads. Start further out, or record more modules.".into(),
        End::Raised(code) => {
            format!("Ended as this instruction failed (exception {code:X}). The program may handle that by itself.")
        }
        End::ThreadEnded => "The thread has ended.".into(),
        End::GameEnded => "The program has ended.".into(),
        End::LetGo => "Ended as Scry let go of the program.".into(),
        End::Failed(why) => format!("Ended: {why}."),
    }
}

fn used_text(session: &Session, used: &Used) -> String {
    let place = session.place(used.address);
    match (used.before.map(|v| used.text(v)), used.after.map(|v| used.text(v))) {
        (Some(before), Some(after)) if before == after => format!("{place} = {after}"),
        (Some(before), Some(after)) => format!("{place} = {before} → {after}"),
        (Some(value), None) | (None, Some(value)) => format!("{place} = {value}"),
        (None, None) => place,
    }
}

fn latest(session: &Session) -> Result<Arc<Trace>, String> {
    session.trace.clone().ok_or_else(|| "there is no trace yet".into())
}

fn query(session: &mut Session, text: &str) -> Result<Query, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("type a register's value, an address or a condition".into());
    }
    if text.contains(['<', '>', '=']) {
        let size = process(session)?.pointer_size();
        return Condition::parse(text, session.modules.clone(), size).map(Query::Condition);
    }
    match text.strip_prefix('#') {
        Some(decimal) => decimal.parse().map(Query::Number).map_err(|_| "this is not a number".into()),
        None => session.eval(text).map(Query::Number),
    }
}

impl Engine {
    pub(crate) fn trace_request(&self, request: Request) -> Result<Reply, String> {
        let mut session = self.session();
        let session = &mut *session;
        match request {
            Request::Trace(TraceDo::Stop) => session.apply(Action::CancelTrace)?,
            Request::Trace(TraceDo::Start { wish }) => session.apply(Action::Trace(TraceWish {
                from: wish.from.0,
                most: wish.most,
                seconds: wish.seconds,
                into_calls: wish.into_calls,
                into_windows: wish.into_windows,
                stays: wish.stays,
                start_if: wish.start_if,
                until_if: wish.until_if,
                until: wish.until,
            }))?,
            Request::TraceRows { rows, open, turned } => {
                let Ok(trace) = latest(session) else { return Ok(Reply::TraceRows(TraceView::default())) };
                let turned: HashSet<u32> = turned.into_iter().collect();
                let state = trace.state();
                let mut view = TraceView {
                    id: Some(trace.id),
                    waiting: state == State::Waits,
                    running: !matches!(state, State::Done(_)),
                    total: trace.count(),
                    ..TraceView::default()
                };
                let place = module_offset(session, trace.plan.from);
                view.state = match &state {
                    State::Waits if session.trace_misses_threads() => format!(
                        "Waits until the program gets to {place}. Some of its threads hide from debuggers, and are not seen."
                    ),
                    State::Waits => format!("Waits until the program gets to {place}"),
                    State::Records => format!("Records from {place}"),
                    State::Done(end) => ending(end, &trace),
                };
                let disassembler = process(session).map(|p| p.is_64).unwrap_or(trace.is_64);
                let mut code = session.disassembler(disassembler);
                trace.read(|record| {
                    let shown = record.shown(0, |line| open != turned.contains(&line));
                    view.count = shown.len();
                    let lowest = record.lowest();
                    for (at, hides) in shown.into_iter().skip(rows.from).take(rows.count.min(PAGE)) {
                        let line = &record.lines[at as usize];
                        let Some(read) = code.lines(record.code(at as usize), line.ip, 1).pop() else { continue };
                        let shown = plain_line(session, &read);
                        view.rows.push(TraceRow {
                            line: at,
                            depth: (line.depth - lowest).max(0) as u32,
                            call: record.has_inside(at as usize),
                            open: hides == 0,
                            address: Address(line.ip),
                            place: module_offset(session, line.ip),
                            text: shown.text,
                            tokens: shown.tokens,
                            used: line.used.map(|used| used_text(session, &used)),
                            used_at: line.used.map(|used| Address(used.address)),
                        });
                    }
                });
                return Ok(Reply::TraceRows(view));
            }
            Request::TraceRegisters { line } => {
                let (trace, process) = (latest(session)?, process(session)?);
                let at = line as usize;
                let moment = trace.read(|record| (at < record.lines.len()).then(|| record.moment(at)));
                let moment = moment.ok_or("there is no such line")?;
                return Ok(Reply::TraceRegisters(registers_of(session, &process, &moment)));
            }
            Request::FindInTrace { text } => {
                let (trace, query) = (latest(session)?, query(session, &text)?);
                let mut found = trace.read(|record| record.find(&query, 0..record.lines.len()));
                found.truncate(MOST_FOUND);
                return Ok(Reply::FindInTrace(found));
            }
            _ => return Err("that is not about a trace".into()),
        }
        Ok(Reply::Done)
    }
}
