//! The Lua Console: code typed in runs at once, says and returns, writes without a question, and names its mistakes.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LineKind, Session};
use std::time::{Duration, Instant};

fn run(s: &mut Session, code: &str) {
    s.apply(Action::RunConsole(code.into())).unwrap();
    let start = Instant::now();
    while s.console.is_running() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        s.poll();
    }
}

fn lines(s: &Session, kind: LineKind) -> Vec<String> {
    s.console.lines.iter().filter(|l| l.kind == kind).map(|l| l.text.clone()).collect()
}

#[test]
fn the_console_prints_returns_writes_and_fails_by_line() {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(16, None).unwrap();
    process.write(at, &[1, 2, 3, 4]).unwrap();

    run(&mut s, "print('hi')\nreturn 6 * 7");
    assert_eq!(lines(&s, LineKind::Said), ["hi"]);
    assert_eq!(lines(&s, LineKind::Returned), ["42"]);

    // No question, and what it wrote stays.
    run(&mut s, &format!("writeInteger(0x{at:X}, 0x55555555)"));
    assert!(s.question().is_none());
    assert_eq!(process.read_vec(at, 4).unwrap(), [0x55; 4]);

    run(&mut s, "local a = 1\nerror('no')");
    let errors = lines(&s, LineKind::Error);
    assert!(errors[0].starts_with("line 2: "), "{errors:?}");
    run(&mut s, "x = = 1");
    assert!(lines(&s, LineKind::Error)[1].starts_with("line 1: "), "{:?}", lines(&s, LineKind::Error));
}
