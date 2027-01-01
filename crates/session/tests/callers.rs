//! Watches who calls the function around a line, on a test program of the engine, in 64 and in 32 bit.

use scry_session::{Action, Session};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Game(Child);

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(s: &Arc<Mutex<Session>>, what: &str, is_so: impl Fn(&Session) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let mut s = s.lock().unwrap();
        s.tick();
        if is_so(&s) {
            return;
        }
        assert!(Instant::now() < end, "{what}: {:?}", s.messages.last().map(|m| &m.text));
        drop(s);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn check(is_64: bool) {
    let bits = if is_64 { "x86_64" } else { "i686" };
    let program = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("called-{bits}.exe"));
    let from = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/examples/callers.rs");
    let target = format!("{bits}-pc-windows-msvc");
    let mut made = Command::new("rustc");
    let made = made.args(["--edition", "2024", "--target", &target, from, "-o"]).arg(&program).status();
    assert!(made.unwrap().success(), "is {target} installed? rustup target add {target}");
    let mut game = Game(Command::new(program).arg("play").stdout(Stdio::piped()).spawn().unwrap());
    let mut line = String::new();
    BufReader::new(game.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let at: Vec<u64> = line.split_whitespace().map(|n| u64::from_str_radix(n, 16).unwrap()).collect();
    let (add_health, eat) = (at[0], at[2]);

    let s = Arc::new(Mutex::new(Session::default()));
    s.lock().unwrap().apply(Action::Attach(game.0.id())).unwrap();
    // From a line in its middle it is the function's first one that counts.
    s.lock().unwrap().apply(Action::WatchCallers { line: add_health + 9, start: None }).unwrap();
    until(&s, "nobody called", |s| s.watches.all.iter().any(|w| w.watch.found() == 5));
    {
        let s = s.lock().unwrap();
        let watching = &s.watches.all[0];
        assert_eq!((watching.watch.address, s.watches.latest), (add_health, Some(watching.id)));
        assert_eq!(watching.guess.is_none(), is_64, "only 64 bit has tables: {:?}", watching.guess);
    }
    // Where the user has said that a function starts, it does.
    {
        let mut s = s.lock().unwrap();
        let header = "void Eat()".into();
        s.apply(Action::SetComment { address: eat, comment: String::new(), header }).unwrap();
        s.apply(Action::WatchCallers { line: eat + 9, start: None }).unwrap();
    }
    until(&s, "nobody eats", |s| s.watches.all.get(1).is_some_and(|w| w.watch.found() == 1));
    {
        let mut s = s.lock().unwrap();
        assert_eq!((s.watches.all[1].watch.address, s.watches.all[1].guess), (eat, None));
        // Asking again goes on with the one there is.
        let id = s.watches.all[0].id;
        s.apply(Action::StopWatch(id)).unwrap();
        s.apply(Action::WatchCallers { line: add_health, start: Some(add_health) }).unwrap();
        assert!(s.watches.all.len() == 2 && s.watches.all[0].watch.is_running());
        s.apply(Action::LetGo).unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.0.try_wait().unwrap(), None, "the game goes on");
}

#[test]
fn the_function_around_a_line_is_watched() {
    check(true);
}

#[test]
fn the_function_around_a_line_is_watched_in_32_bit() {
    check(false);
}
