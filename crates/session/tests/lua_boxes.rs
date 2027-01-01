//! `showMessage`, `messageDialog`, `inputQuery` and `getMainForm` in cheats. The game is this program.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaBox, LuaRule, Session};
use scry_table::{NodeId, Place};
use std::time::{Duration, Instant};

fn start() -> (Session, Process, u64) {
    let mut s = Session::default();
    s.consent.rule = LuaRule::Always;
    s.apply(Action::Attach(std::process::id())).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(64, None).unwrap();
    (s, process, at)
}

fn add(s: &mut Session, on: &str, off: &str) -> NodeId {
    let text = format!("[ENABLE]\n{{$lua}}\n{on}\n[DISABLE]\n{{$lua}}\n{off}\n");
    s.apply(Action::AddWrittenScript { description: "Gold".into(), text, place: Place::Inside(None) }).unwrap();
    *s.table.all_entries().last().unwrap()
}

fn until(s: &mut Session, is_so: impl Fn(&Session) -> bool) {
    let start = Instant::now();
    while !is_so(s) {
        assert!(start.elapsed() < Duration::from_secs(20), "it never happens: {:?}", s.messages);
        std::thread::sleep(Duration::from_millis(1));
        s.poll();
    }
}

fn turn(s: &mut Session, entry: NodeId, on: bool) {
    s.turn_error = None;
    s.apply(Action::Freeze { entry, on }).unwrap();
}

/// Waits for a box and presses the button that gives this.
fn answer(s: &mut Session, button: Option<i64>, text: &str) -> LuaBox {
    until(s, |s| s.lua_box().is_some());
    let ask = s.lua_box().unwrap().clone();
    s.apply(Action::AnswerBox { id: ask.id, button, text: text.into() }).unwrap();
    ask
}

fn done(s: &mut Session) {
    until(s, |s| !s.is_turning());
    assert_eq!(s.turn_error, None);
}

#[test]
fn boxes_give_what_cheat_engines_do() {
    let (mut s, process, at) = start();
    let on = format!(
        "local f = getMainForm()\nf.Caption = 'x' .. f.Caption\nf.show()\nshowMessage('hello')\n\
         local n = inputQuery('Gold', 'How much?', '5')\nwriteByte(0x{at:X}, tonumber(n))\n\
         if messageDialog('Sure?', mtConfirmation, mbYes, mbNo) == mrYes then writeByte(0x{:X}, 1) end\n\
         if inputQuery('a', 'b', '') == nil then writeByte(0x{:X}, 2) end",
        at + 1,
        at + 2
    );
    let entry = add(&mut s, &on, "");
    turn(&mut s, entry, true);
    let ask = answer(&mut s, Some(1), "");
    assert_eq!((ask.text.as_str(), ask.from.as_str(), ask.buttons), ("hello", "Gold", vec![("OK", 1)]));
    let ask = answer(&mut s, Some(1), "42");
    assert_eq!((ask.caption.as_str(), ask.input.as_deref()), ("Gold", Some("5")));
    assert_eq!(answer(&mut s, Some(6), "").buttons, [("Yes", 6), ("No", 7)]);
    answer(&mut s, None, "typed");
    done(&mut s);
    assert_eq!(process.read_vec(at, 3).unwrap(), [42, 1, 2]);
}

#[test]
fn a_box_does_not_hold_up_turning_off() {
    let (mut s, process, at) = start();
    let other = add(&mut s, &format!("writeByte(0x{at:X}, 1)"), &format!("showMessage('bye')\nwriteByte(0x{at:X}, 0)"));
    let asks = add(&mut s, &format!("writeByte(0x{:X}, 1)\nshowMessage('wait')", at + 1), "");
    turn(&mut s, other, true);
    done(&mut s);
    turn(&mut s, asks, true);
    until(&mut s, |s| s.lua_box().is_some());
    // The one that asks stays off and its write is put back; the other one goes off, with a box of its own.
    turn(&mut s, other, false);
    until(&mut s, |s| s.lua_box().is_some_and(|b| b.text == "bye"));
    answer(&mut s, Some(1), "");
    done(&mut s);
    assert!(!s.is_active(asks) && !s.is_active(other));
    assert_eq!(process.read_vec(at, 2).unwrap(), [0, 0]);
    // Cancelling and leaving take the box away.
    for leave in [Action::CancelTurning(asks), Action::LetGo] {
        turn(&mut s, asks, true);
        until(&mut s, |s| s.lua_box().is_some());
        s.apply(leave).unwrap();
        assert!(s.lua_box().is_none() && !s.is_turning());
        until(&mut s, |_| process.read_vec(at + 1, 1).unwrap() == [0]);
    }
}

#[test]
fn the_box_of_a_timer_goes_with_its_cheat() {
    let (mut s, _, _) = start();
    let entry = add(&mut s, "createTimer(10, function() showMessage('tick') end)", "");
    turn(&mut s, entry, true);
    done(&mut s);
    until(&mut s, |s| s.lua_box().is_some());
    turn(&mut s, entry, false);
    done(&mut s);
    assert!(!s.is_active(entry) && s.lua_box().is_none());
}
