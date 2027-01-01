//! Tries the Mono collector on a running program: compiles methods in it and says where their code is.
//!
//! `cargo run -p scry-core --example collector -- <pid> Class.Method...`

use scry_core::metadata::{collector::Collector, read};
use scry_core::process::Process;
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let pid = args.next().and_then(|a| a.parse().ok()).expect("which process?");
    let process = Arc::new(Process::open(pid).unwrap());
    let modules = process.modules().unwrap();
    let found = read(&process, &modules, &Default::default()).unwrap();
    let start = Instant::now();
    let mut collector = Collector::attach(process.clone(), &modules).unwrap();
    println!("attached in {:?}", start.elapsed());
    for wanted in args {
        let (class, method) = wanted.rsplit_once('.').expect("Class.Method");
        let class = found.classes.iter().position(|c| c.full_name() == class).expect("no such class");
        for (i, m) in found.classes[class].methods.iter().enumerate().filter(|(_, m)| m.name == method) {
            if let Some(why) = found.why_no_code(class, i) {
                println!("{wanted}: {why}");
                continue;
            }
            let start = Instant::now();
            let home = found.home(&*process, class).expect("the game has changed");
            let result = collector.compile(home, m.token, &m.name).map(|at| format!("{at:X}"));
            println!("{wanted} ({} arguments): {result:?} in {:?}", m.args.len(), start.elapsed());
        }
    }
}
