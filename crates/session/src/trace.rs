//! Records what the game does from an instruction on: what the user asks for, and the latest trace.

use crate::Session;
use scry_core::condition::Condition;
use scry_core::trace::{MOST_LINES, Plan, TraceWish};
use std::time::Duration;

/// No game stands so slow a pace for longer.
const MOST_SECONDS: u64 = 600;

fn number(text: &str, most: u64, what: &str) -> Result<u64, String> {
    // As one may write large ones.
    let plain: String = text.chars().filter(|c| !matches!(c, ',' | '.' | ' ' | '_')).collect();
    let number = plain.parse().ok().filter(|n| (1..=most).contains(n));
    number.ok_or_else(|| format!("{what}: a number from 1 to {most}"))
}

impl Session {
    /// What is wrong with a wish, or what it comes down to.
    pub fn trace_plan(&mut self, wish: &TraceWish) -> Result<Plan, String> {
        let about =
            |what: &str, condition: Result<Option<Condition>, String>| condition.map_err(|e| format!("{what}: {e}"));
        let until = match wish.until.trim() {
            "" => None,
            text => Some(self.eval(text).map_err(|e| format!("Stop at: {e}"))?),
        };
        Ok(Plan {
            most: number(&wish.most, MOST_LINES as u64, "Instructions")? as usize,
            time: Duration::from_secs(number(&wish.seconds, MOST_SECONDS, "Seconds")?),
            into_calls: wish.into_calls,
            into_windows: wish.into_windows,
            stays: wish.stays,
            start_if: about("Start if", self.condition(&wish.start_if))?,
            until,
            until_if: about("Stop if", self.condition(&wish.until_if))?,
            ..Plan::new(wish.from)
        })
    }

    pub(crate) fn start_trace(&mut self, wish: &TraceWish) -> Result<(), String> {
        let plan = self.trace_plan(wish)?;
        let trace = self.start_watcher()?.trace(plan)?;
        self.trace = Some(trace);
        Ok(())
    }

    pub(crate) fn cancel_trace(&mut self) {
        if let Some(trace) = &self.trace {
            trace.cancel();
        }
    }

    /// Whether some threads hide from debuggers, so that a trace may wait for ever.
    pub fn trace_misses_threads(&self) -> bool {
        self.watches.watcher.as_ref().is_some_and(|watcher| watcher.hides())
    }
}
