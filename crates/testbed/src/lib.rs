//! Starts the testbed for a test, and ends it after.
//!
//! Tests that need it are ignored by `cargo test`: run them with `just test-live`.

#![allow(clippy::expect_used, reason = "part of tests: a panic is how they fail")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

/// How long the start of a thread takes after the command `slow`.
pub const SLOWNESS: Duration = Duration::from_millis(300);

pub struct Testbed {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// The latest value and the address of each name in main.rs.
    values: HashMap<String, (String, u64)>,
}

impl Testbed {
    pub fn start() -> Self {
        let program = program("scry-testbed.exe");
        let mut child =
            Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the testbed starts");
        let mut testbed = Testbed {
            input: child.stdin.take().expect("it was asked for"),
            output: BufReader::new(child.stdout.take().expect("it was asked for")),
            child,
            values: HashMap::new(),
        };
        testbed.read();
        testbed
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    fn read(&mut self) {
        loop {
            let mut line = String::new();
            let length = self.output.read_line(&mut line).expect("it answers");
            assert_ne!(length, 0, "the testbed ended: {:?}", self.child.try_wait());
            let words: Vec<&str> = line.split_whitespace().collect();
            let [name, value, address] = words[..] else {
                panic!("the testbed said {line}");
            };
            let address = u64::from_str_radix(address, 16).expect("an address");
            self.values.insert(name.into(), (value.into(), address));
            if name == "gold" {
                return;
            }
        }
    }

    /// A command of main.rs. An empty one changes gold and health.
    pub fn tell(&mut self, command: &str) {
        writeln!(self.input, "{command}").expect("the testbed runs");
        self.read();
    }

    pub fn address(&self, name: &str) -> u64 {
        self.values[name].1
    }

    pub fn value(&mut self, name: &str) -> String {
        self.tell("show");
        self.values[name].0.clone()
    }

    /// Panics unless it answers and its threads go on.
    pub fn is_well(&mut self) {
        for name in ["calm", "by_new_threads"] {
            let before = self.value(name);
            let changed = (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                self.value(name) != before
            });
            assert!(changed, "{name} stands still");
        }
    }

    pub fn has_ended(&mut self) -> bool {
        self.child.try_wait().is_ok_and(|status| status.is_some())
    }

    pub fn end(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

impl Drop for Testbed {
    fn drop(&mut self) {
        self.end();
    }
}

/// A program that was built beside the test.
pub fn program(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("a test is a program");
    let built = test.ancestors().map(|folder| folder.join(name));
    let mut built = built.filter(|path| path.exists());
    built.next().unwrap_or_else(|| panic!("{name} is not built: run `just test-live`"))
}
