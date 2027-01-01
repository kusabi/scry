//! `check <table or folder> [pid]`: goes through every script of each table against a running game, changing
//! nothing, and counts why those that fail do. Without a process ID it is the testbed, which has to be built.
//! With `--run` and a process ID, also turns each one on and off again. With `--all`, prints each script.

use scry_session::{Action, EntryKind, Session};
use scry_table::NodeId;
use scry_testbed::Testbed;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut words = args.iter().filter(|a| !a.starts_with("--"));
    let at = PathBuf::from(words.next().expect("a table or a folder"));
    let pid: Option<u32> = words.next().map(|pid| pid.parse().expect("a process ID"));
    let is_run = args.iter().any(|a| a == "--run");
    assert!(!is_run || pid.is_some(), "--run needs a process ID");
    let is_all = args.iter().any(|a| a == "--all");
    let testbed = pid.is_none().then(Testbed::start);
    let pid = pid.or_else(|| testbed.as_ref().map(Testbed::pid)).expect("a program");

    let mut tables = Vec::new();
    find(&at, &mut tables);
    tables.sort();
    let (mut good, mut bad, mut with_lua) = (0, 0, 0);
    let mut reasons: HashMap<String, (usize, HashSet<String>)> = HashMap::new();
    for table in tables {
        let name = table.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut s = Session::default();
        if let Err(e) = s.apply(Action::OpenTable(table.clone())) {
            println!("{name}\t\tNOT OPENED {e}");
            continue;
        }
        s.apply(Action::Attach(pid)).unwrap();
        for entry in s.table.all_entries() {
            if s.kind(entry) != EntryKind::Script {
                continue;
            }
            let text = s.table.value(entry, "AssemblerScript").unwrap_or_default();
            with_lua += usize::from(text.to_lowercase().contains("{$lua}"));
            let mut result = check(&mut s, entry, text);
            if is_run && result.is_ok() {
                result = turn(&mut s, entry, true).and_then(|_| turn(&mut s, entry, false));
                result = result.map(|_| "went on and off".into());
            }
            *if result.is_ok() { &mut good } else { &mut bad } += 1;
            let said = result.clone().unwrap_or_else(|e| format!("FAILED {}", e.replace(['\n', '\r'], " ")));
            if is_all {
                println!("{name}\t{}\t{said}", s.table.description(entry).replace(['\t', '\n', '\r'], " "));
            }
            if let Err(e) = result {
                let reason = reasons.entry(kind_of(&e)).or_default();
                reason.0 += 1;
                reason.1.insert(name.clone());
            }
        }
    }
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    for (reason, (count, tables)) in reasons {
        println!("{count}\t{} tables\t{reason}", tables.len());
    }
    println!("{good} good, {bad} failed, {with_lua} with Lua");
}

fn find(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_dir() {
        for inside in std::fs::read_dir(at).into_iter().flatten().flatten() {
            find(&inside.path(), out);
        }
    } else if at.extension().is_some_and(|e| e.eq_ignore_ascii_case("ct"))
        && !at.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ExceptionAutoSave_"))
    {
        out.push(at.to_path_buf());
    }
}

/// The reason without what differs from script to script.
fn kind_of(problem: &str) -> String {
    let mut text = problem.replace(['\n', '\r'], " ");
    if let Some(rest) = text.strip_prefix("line ")
        && let Some((_, rest)) = rest.split_once(": ")
    {
        text = rest.to_string();
    }
    // The first of these, and no more of the line than says what it is.
    for mark in ["this pattern", "was not found", "is unknown", "unknown", "in \""] {
        if let Some(at) = text.find(mark) {
            let head: String = text[..at].chars().take(30).collect();
            return format!("{}{mark}", head.split(['\'', '"']).next().unwrap_or_default());
        }
    }
    text.chars().take(160).collect()
}

fn check(s: &mut Session, entry: NodeId, text: String) -> Result<String, String> {
    s.apply(Action::CheckScript { text, entry: Some(entry) }).map_err(|e| e.to_string())?;
    for _ in 0..8000 {
        match &s.check {
            Some(check) if check.result.is_some() => break,
            Some(_) => wait(s),
            None => return Err("the check went away".into()),
        }
    }
    let check = s.check.take().and_then(|c| c.result);
    check.unwrap_or_else(|| Err("the check does not end".into())).map_err(|e| e.to_string())
}

fn wait(s: &mut Session) {
    std::thread::sleep(Duration::from_millis(5));
    s.poll();
}

fn turn(s: &mut Session, entry: NodeId, on: bool) -> Result<String, String> {
    s.apply(Action::Freeze { entry, on }).map_err(|e| e.to_string())?;
    while s.is_turning() {
        wait(s);
    }
    s.turn_error.take().map_or(Ok(String::new()), Err)
}
