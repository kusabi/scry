//! The speed of a game through the session: when it begins, and that it ends with the session's hold on the game.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, Session};
use scry_table::Place;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

struct Game(Child);

impl Game {
    /// The program that the engine's tests use, see there.
    fn start() -> Game {
        static MADE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let program = MADE.get_or_init(|| {
            let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("clocks-session.exe");
            let from = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/examples/clocks.rs");
            let made = Command::new("rustc").args(["--edition", "2024", from, "-o"]).arg(&out).status();
            assert!(made.unwrap().success());
            out
        });
        let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut String::new()).unwrap();
        Game(child)
    }

    /// The first bytes of one of the functions.
    fn start_of_ticks(&self) -> Vec<u8> {
        let process = Process::open(self.0.id()).unwrap();
        let at = scry_core::exports::find(&process, &process.modules().unwrap(), "kernel32.GetTickCount64");
        process.read_vec(at.unwrap(), 16).unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn it_begins_when_asked_and_ends_with_us() {
    let (game, other) = (Game::start(), Game::start());
    let untouched = game.start_of_ticks();
    let mut s = Session::default();
    assert!(s.apply(Action::SetSpeed(2.0)).unwrap_err().contains("attach"));
    s.apply(Action::Attach(game.0.id())).unwrap();
    assert_eq!((s.speed(), s.speed_ahead()), (1.0, None));
    for speed in [0.0, -2.0, f64::NAN, 1e6] {
        assert!(s.apply(Action::SetSpeed(speed)).unwrap_err().starts_with("The speed has to be"));
    }
    s.apply(Action::SetSpeed(1.0)).unwrap();
    assert_eq!(game.start_of_ticks(), untouched, "nobody has asked for another speed yet");

    for leave in [Action::Detach, Action::Attach(other.0.id()), Action::LetGo] {
        s.apply(Action::SetSpeed(3.0)).unwrap();
        assert_eq!(s.speed(), 3.0);
        assert_ne!(game.start_of_ticks(), untouched);
        std::thread::sleep(std::time::Duration::from_millis(300));
        s.apply(leave).unwrap();
        assert_eq!((s.speed(), s.speed_ahead()), (1.0, None));
        // It is ahead now, and stays so.
        s.apply(Action::Attach(game.0.id())).unwrap();
        assert_eq!(s.speed(), 1.0);
        assert!(s.speed_ahead().unwrap() > 0.1);
    }

    // What an earlier Scry left behind when it was ended.
    s.apply(Action::SetSpeed(0.5)).unwrap();
    std::mem::forget(s);
    let mut s = Session::default();
    s.apply(Action::Attach(game.0.id())).unwrap();
    assert_eq!(s.speed(), 0.5);

    drop(game);
    s.apply(Action::Detach).unwrap();
    assert!(s.messages.iter().all(|m| !m.is_error), "a game that has ended needs nothing");
}

#[test]
fn lua_sets_it_once_allowed_and_a_failed_script_puts_it_back() {
    let game = Game::start();
    let mut s = Session::default();
    s.apply(Action::Attach(game.0.id())).unwrap();

    let turn = |s: &mut Session, name: &str, code: &str| {
        let (description, place) = (name.to_string(), Place::Inside(None));
        let text = format!("[ENABLE]\nluacall({code})\n[DISABLE]\nluacall(speedhack_setSpeed(1))\n");
        s.apply(Action::AddWrittenScript { description, text, place }).unwrap();
        let entry = s.table.all_entries().into_iter().rfind(|e| s.table.description(*e) == name).unwrap();
        s.turn_error = None;
        s.apply(Action::Freeze { entry, on: true }).unwrap();
        while s.is_turning() && s.question().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            s.poll();
        }
        entry
    };

    s.consent.rule = LuaRule::Ask;
    turn(&mut s, "asks", "speedhack_setSpeed(3)");
    let question = s.question().expect("a question");
    assert_eq!(question.writes, ["speedhack_setSpeed"]);
    let id = question.id;
    assert_eq!(s.speed(), 1.0);
    s.apply(Action::AnswerLua { id, yes: false }).unwrap();

    s.consent.rule = LuaRule::Always;
    turn(&mut s, "fails", "(function() speedhack_setSpeed(3) error('no') end)()");
    assert!(s.turn_error.is_some());
    assert_eq!(s.speed(), 1.0);

    // The same when it fails after its Lua is through.
    turn(&mut s, "fails later", "speedhack_setSpeed(3))\nnowhere+10:\ndb 90\n//(");
    assert!(s.turn_error.is_some());
    assert_eq!(s.speed(), 1.0);

    let entry = turn(&mut s, "fast", "speedhack_setSpeed(3)");
    assert_eq!((s.turn_error.clone(), s.speed()), (None, 3.0));
    s.apply(Action::Freeze { entry, on: false }).unwrap();
    while s.is_turning() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        s.poll();
    }
    assert_eq!(s.speed(), 1.0);
}
