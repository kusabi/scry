//! `check <table> <pid>`: goes through every script of a table against a running game, changing nothing.
//! With `--run`, also turns each one on and off again.

use scry_session::{Action, EntryKind, Session};
use scry_table::NodeId;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut s = Session::default();
    s.apply(Action::OpenTable(args[0].clone().into())).unwrap();
    s.apply(Action::Attach(args[1].parse().unwrap())).unwrap();
    let (mut good, mut bad) = (0, 0);
    for entry in s.table.all_entries() {
        if s.kind(entry) != EntryKind::Script {
            continue;
        }
        let text = s.table.value(entry, "AssemblerScript").unwrap_or_default();
        s.apply(Action::CheckScript { text, entry: Some(entry) }).unwrap();
        while s.check.as_ref().unwrap().result.is_none() {
            wait(&mut s);
        }
        let mut result = s.check.take().unwrap().result.unwrap().map_err(|e| e.to_string());
        if args.iter().any(|a| a == "--run") && result.is_ok() {
            result = turn(&mut s, entry, true).and_then(|_| turn(&mut s, entry, false));
            result = result.map(|_| "went on and off".into());
        }
        *if result.is_ok() { &mut good } else { &mut bad } += 1;
        println!("{}: {}", s.table.description(entry), result.unwrap_or_else(|e| format!("FAILED {e}")));
    }
    println!("{good} good, {bad} failed");
}

fn wait(s: &mut Session) {
    std::thread::sleep(Duration::from_millis(5));
    s.poll();
}

fn turn(s: &mut Session, entry: NodeId, on: bool) -> Result<String, String> {
    s.apply(Action::Freeze { entry, on })?;
    while s.is_turning() {
        wait(s);
    }
    s.turn_error.take().map_or(Ok(String::new()), Err)
}
