//! `showMessage`, `messageDialog` and `inputQuery`: the Lua of a cheat shows a box and waits for the answer.
//!
//! The Lua waits on its own thread, so the window goes on; the wait does not count towards its limits. The box belongs
//! to the attempt that runs that Lua: whatever ends it (cancel, delete, detach, exit) takes the box away too. As Lua
//! can only be used by one, turning something off must not wait for a box: a cheat that is being turned on is then
//! left off, anything else gets the box closed, and each further one of that run.
//!
//! A check shows none, and answers as if the first button was pressed.

use crate::Session;
use crate::console::Console;
use crate::lua::turns::FromLua;
use crate::lua::write::change;
use crate::script::{Attempt, Turn};
use mlua::{Lua, LuaString};
use scry_core::script::Section;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Boxes of one part of a script. A loop that shows them again and again ends here.
const MOST: usize = 100;
const LONGEST: usize = 4000;
const LONGEST_CAPTION: usize = 200;
/// `mrCancel`: what a box that is closed gives.
const CLOSED: i64 = 2;
/// The text of each button of `messageDialog` and what it gives, in the order of `mbYes`, `mbNo` and so on.
const BUTTONS: [(&str, i64); 12] = [
    ("Yes", 6),
    ("No", 7),
    ("OK", 1),
    ("Cancel", CLOSED),
    ("Abort", 3),
    ("Retry", 4),
    ("Ignore", 5),
    ("All", 8),
    ("No to all", 9),
    ("Yes to all", 10),
    ("Help", 0),
    ("Close", 11),
];

/// A box that waits for the user.
#[derive(Clone, Debug)]
pub struct LuaBox {
    pub id: u64,
    /// The cheat, or the console.
    pub from: String,
    /// What the Lua calls it, empty when it does not.
    pub caption: String,
    pub text: String,
    /// `mtWarning` or `mtError`.
    pub is_warning: bool,
    /// What to type starts as this. None: only buttons.
    pub input: Option<String>,
    /// Text and result, the main one first.
    pub buttons: Vec<(&'static str, i64)>,
}

/// The button's result and what was typed.
pub(crate) type Reply = (i64, String);

pub(crate) struct Shown {
    pub ask: LuaBox,
    reply: Sender<Reply>,
}

fn cut(text: Option<LuaString>, most: usize) -> String {
    let Some(text) = text else { return String::new() };
    let text = text.to_string_lossy();
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text,
    }
}

type Args = (LuaString, Option<LuaString>, Option<i64>, Option<LuaString>, Option<Vec<i64>>);

/// `text, caption, kind, input, buttons`, and gives the result and what was typed.
fn show(lua: &Lua, (text, caption, kind, input, buttons): Args) -> mlua::Result<(i64, String)> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut buttons: Vec<_> =
        buttons.unwrap_or_default().iter().filter_map(|b| BUTTONS.get(usize::try_from(*b).ok()?).copied()).collect();
    if buttons.is_empty() {
        buttons.push(BUTTONS[2]);
    }
    let input = input.map(|input| cut(Some(input), LONGEST));
    let (reply, answer) = channel();
    let ask = LuaBox {
        id: NEXT.fetch_add(1, Relaxed),
        from: String::new(),
        caption: cut(caption, LONGEST_CAPTION),
        text: cut(Some(text), LONGEST),
        is_warning: matches!(kind, Some(0 | 1)),
        input,
        buttons,
    };
    let first = (ask.buttons[0].1, ask.input.clone().unwrap_or_default());
    let progress = change(lua, |w| {
        w.on_time()?;
        if w.block.as_ref().is_some_and(|b| b.is_check) {
            return Ok(None);
        }
        w.writing.boxes += 1;
        if w.writing.boxes > MOST {
            return Err("this Lua shows too many boxes".into());
        }
        let desk = w.desk.as_ref().ok_or("no box can be shown here")?;
        desk.send.send(FromLua::Show(Box::new(Shown { ask, reply }))).map_err(|_| "cancelled")?;
        Ok(Some(w.progress.clone()))
    })?;
    let Some(progress) = progress else { return Ok(first) };
    let start = Instant::now();
    let reply = loop {
        match answer.recv_timeout(Duration::from_millis(10)) {
            Ok(reply) => break reply,
            Err(RecvTimeoutError::Timeout) if !progress.cancel.load(Relaxed) => {}
            Err(_) => return Err(mlua::Error::runtime("cancelled")),
        }
    };
    change(lua, |w| {
        w.until += start.elapsed();
        w.on_time()
    })?;
    Ok(reply)
}

pub(crate) fn setup(lua: &Lua, native: &mlua::Table) -> mlua::Result<()> {
    native.set("box", lua.create_function(show)?)
}

impl Attempt {
    /// From its Lua, which waits.
    pub(crate) fn show_box(&mut self, mut shown: Shown) {
        if self.is_dismissed {
            _ = shown.reply.send((CLOSED, String::new()));
            return;
        }
        shown.ask.from.clone_from(&self.name);
        self.shown = Some(shown);
    }

    fn answer_box(&mut self, id: u64, reply: &Reply) -> bool {
        match self.shown.take_if(|s| s.ask.id == id) {
            Some(shown) => {
                _ = shown.reply.send(reply.clone());
                true
            }
            None => false,
        }
    }

    /// The box and all that follow.
    fn dismiss(&mut self) {
        self.is_dismissed = true;
        if let Some(shown) = self.shown.take() {
            _ = shown.reply.send((CLOSED, String::new()));
        }
    }
}

impl Console {
    pub(crate) fn stop(&mut self) {
        self.attempt = None;
    }
}

impl Session {
    /// The box that the Lua of a cheat waits at.
    pub fn lua_box(&self) -> Option<&LuaBox> {
        let turning = self.turns.iter().filter_map(|t| t.attempt.as_ref());
        let all = turning.chain(&self.timers.run).chain(&self.console.attempt);
        all.filter_map(|a| a.shown.as_ref()).map(|s| &s.ask).next()
    }

    fn attempts(&mut self) -> impl Iterator<Item = &mut Attempt> {
        let turning = self.turns.iter_mut().filter_map(|t| t.attempt.as_mut());
        turning.chain(&mut self.timers.run).chain(&mut self.console.attempt)
    }

    /// `button` is the result of the one that was pressed, None when the box was closed.
    pub(crate) fn answer_box(&mut self, id: u64, button: Option<i64>, text: String) {
        let reply = (button.unwrap_or(CLOSED), if button.is_some() { text } else { String::new() });
        if self.attempts().any(|a| a.answer_box(id, &reply)) {
            // A timer gets its time again before others may cut it short.
            self.timers.since = Some(Instant::now());
        }
    }

    /// Something is to be turned off, which needs Lua or the place in line.
    pub(crate) fn close_boxes(&mut self) {
        let is_under_off = |turns: &std::collections::VecDeque<Turn>| {
            turns.iter().any(|t| !t.on && !t.is_timer() && t.attempt.is_some())
        };
        // Turned on by nothing that is being turned off: it stays off, and says so.
        if !is_under_off(&self.turns) {
            let is_on = |t: &&Turn| {
                t.attempt.as_ref().is_some_and(|a| a.shown.is_some() && a.section == Section::Enable && !t.is_timer())
            };
            let boxed: Vec<_> = self
                .turns
                .iter()
                .filter(is_on)
                .filter_map(|t| Some((*t.entries.front()?, t.attempt.as_ref()?.name.clone())))
                .collect();
            for (entry, name) in boxed {
                self.cancel_turning(entry);
                self.say(format!("{name} stays off: its box was closed to turn something off"), false);
            }
        }
        for attempt in self.attempts().filter(|a| a.shown.is_some()) {
            attempt.dismiss();
        }
    }

    /// A box that was opened while something already waited to go off.
    pub(crate) fn close_boxes_in_the_way(&mut self) {
        let waits = |t: &Turn| !t.on && !t.is_timer() && t.attempt.as_ref().is_none_or(|a| !a.has_run());
        if self.lua_box().is_some() && self.turns.iter().any(waits) {
            self.close_boxes();
        }
    }
}
