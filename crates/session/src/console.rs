//! The Lua Console: Lua typed in at once, against the game, apart from the table's scripts.
//!
//! The code runs as the `{$lua}` block of a script that is on once: the same functions, limit and way of stopping as
//! in a cheat. No question about writing to the game, as the user typed it. What it wrote stays, as typing a value does.

use crate::lua::consent::Leave;
use crate::script::Attempt;
use crate::{Action, Session};
use scry_core::script::{Section, Traces};

/// Lines that the console keeps.
const MOST_LINES: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// What was typed.
    Input,
    /// What the code printed.
    Said,
    /// What it returned.
    Returned,
    Error,
}

pub struct Line {
    pub kind: LineKind,
    pub text: String,
}

#[derive(Default)]
pub struct Console {
    pub lines: Vec<Line>,
    pub(crate) attempt: Option<Attempt>,
    /// The first of the code is this line of the script that Lua gets.
    first: usize,
}

impl Console {
    pub fn is_running(&self) -> bool {
        self.attempt.is_some()
    }

    fn add(&mut self, kind: LineKind, text: impl Into<String>) {
        self.lines.push(Line { kind, text: text.into() });
        if self.lines.len() > MOST_LINES {
            self.lines.remove(0);
        }
    }
}

impl Session {
    pub(crate) fn run_console(&mut self, code: String) -> Result<(), String> {
        if self.console.attempt.is_some() {
            return Err("the console is still running the code before".into());
        }
        self.process()?;
        let header = "[ENABLE]\n{$lua}\n";
        self.console.first = header.lines().count() + 1;
        for line in code.lines() {
            self.console.add(LineKind::Input, line);
        }
        let text = format!("{header}{code}\n{{$asm}}\n[DISABLE]\n");
        let mut attempt = Attempt::new("Console".into(), &text, Section::Enable, Traces::default());
        attempt.is_console = true;
        attempt.leave = Leave::Any;
        self.console.attempt = Some(attempt);
        self.go_on_console();
        Ok(())
    }

    pub(crate) fn go_on_console(&mut self) {
        let Some(mut attempt) = self.console.attempt.take() else { return };
        match self.go_on_with(&mut attempt, false) {
            Ok(None) => self.console.attempt = Some(attempt),
            Ok(Some(_)) => {
                if let Some(journal) = attempt.journal_out() {
                    journal.keep();
                }
                for (name, at) in &attempt.work_names() {
                    match at {
                        Some(at) => _ = self.registered.insert(name.clone(), *at),
                        None => _ = self.registered.remove(name),
                    }
                }
                if let Some(script) = &mut self.table_script {
                    script.take_over(attempt.work_mut());
                    self.names_revision += 1;
                }
                for text in std::mem::take(&mut attempt.said) {
                    self.console.add(LineKind::Said, text);
                }
                for text in std::mem::take(&mut attempt.returned).into_iter().filter(|t| !t.is_empty()) {
                    self.console.add(LineKind::Returned, text);
                }
            }
            Err(e) => {
                self.give_up(&mut attempt);
                for text in std::mem::take(&mut attempt.said) {
                    self.console.add(LineKind::Said, text);
                }
                let first = self.console.first;
                let place =
                    e.line.map(|l| format!("line {}: ", l.saturating_sub(first - 1).max(1))).unwrap_or_default();
                self.console.add(LineKind::Error, format!("{place}{}", e.text));
            }
        }
    }

    pub(crate) fn console_action(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::RunConsole(code) => self.run_console(code),
            Action::CancelConsole => {
                self.console.attempt = None;
                Ok(())
            }
            _ => {
                self.console.lines.clear();
                Ok(())
            }
        }
    }
}
