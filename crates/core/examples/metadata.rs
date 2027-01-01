//! Tries the reader of metadata on a running game, from outside: what was found, and where things are.
//!
//! `cargo run -p scry-core --example metadata -- <pid> [Class.staticField | Class:Method | Class]...`

use scry_core::metadata::{Place, read};
use scry_core::process::Process;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let pid = args.next().and_then(|a| a.parse().ok()).expect("which process?");
    let process = Process::open(pid).unwrap();
    let modules = process.modules().unwrap();
    let start = Instant::now();
    let found = match read(&process, &modules, &Default::default()) {
        Ok(found) => found,
        Err(e) => return println!("{e:?} after {:?}", start.elapsed()),
    };
    println!("{} classes in {} files, {:?}", found.classes.len(), found.assemblies.len(), start.elapsed());
    let start = Instant::now();
    let compiled = found.compiled(&process);
    println!("{} methods compiled, {:?}", compiled.len(), start.elapsed());
    for name in args {
        let start = Instant::now();
        if let Some(at) = found.find_method(&compiled, &name) {
            let back = at.as_ref().ok().and_then(|at| compiled.at(*at + 1));
            let back = back.and_then(|m| found.method_name(m.class, m.token));
            println!("{name}: {at:X?}, one byte on is {back:?}");
            continue;
        }
        if let Some(at) = found.find(&process, &name) {
            println!("{name}: {at:X?} ({:?})", start.elapsed());
            continue;
        }
        for (i, class) in found.classes.iter().enumerate().filter(|(_, c)| c.name == name || c.full_name() == name) {
            let parent = class.parent.as_ref().map_or("nothing", |p| &p.text);
            println!("{:?} {} : {parent}", class.kind, class.full_name());
            for level in found.look(&process, i) {
                println!("  {} {:X?}", level.class.full_name(), level.handle);
                for m in level.fields {
                    let is_static = if m.field.is_static { "static " } else { "" };
                    let place = match m.place {
                        Place::Offset(at) => format!("+{at:X}"),
                        Place::Address(at) => format!("{at:X}"),
                        other => format!("{other:?}"),
                    };
                    println!("    {place:>12} {is_static}{} {}", m.kind.text, m.field.name);
                }
            }
            println!("  plain: {:X?}", found.plain_fields(&process, i));
        }
    }
}
