//! `change <pid> <address> [count]`: writes a script for each of so many instructions from an address on, by its bytes
//! and by its address, turns it on and off, and compares the bytes. With one it shows the scripts and leaves each on for 2 seconds. For a test program: it changes running code.

use scry_core::Memory;
use scry_core::change::By;
use scry_core::code::Disassembler;
use scry_core::script::add_to;
use scry_session::{Action, Session};
use scry_table::Place;
use std::time::Duration;

fn wait(s: &mut Session) {
    std::thread::sleep(Duration::from_millis(5));
    s.poll();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut s = Session::default();
    s.apply(Action::Attach(args[0].parse().unwrap())).unwrap();
    let process = s.process.clone().unwrap();
    let start = s.eval(&args[1]).unwrap();
    let count = args.get(2).map_or(1, |n| n.parse().unwrap());
    let lines = Disassembler::new(process.is_64, s.modules.clone()).lines(&*process, start, count);
    let (mut good, mut careful, mut refused) = (0, 0, 0);
    for line in lines {
        for by in [By::Bytes, By::Address] {
            let address = line.address;
            s.apply(Action::StudyCode { address, by }).unwrap();
            while s.study.as_ref().unwrap().result.is_none() {
                wait(&mut s);
            }
            let site = match s.study.take().unwrap().result.take().unwrap() {
                Ok(site) if site.warnings.is_empty() => site,
                Ok(site) => {
                    println!("{address:X} {}: {}", line.text(), site.warnings.join(" "));
                    careful += 1;
                    continue;
                }
                Err(e) => {
                    println!("{address:X} {}: refused, {e}", line.text());
                    refused += 1;
                    continue;
                }
            };
            let halves = site.script("test_change");
            let text = add_to("", &halves.enable, &halves.disable).unwrap();
            if count == 1 {
                println!("{text}");
            }
            let old = process.read_vec(address - 16, 64).unwrap();
            s.apply(Action::NewTable).unwrap();
            assert_eq!(s.name_problem("test_change", None), None);
            let (description, place) = ("Test".into(), Place::Inside(None));
            s.apply(Action::AddWrittenScript { description, text: text.clone(), place }).unwrap();
            let entry = s.table.all_entries()[0];
            for on in [true, false] {
                s.apply(Action::Freeze { entry, on }).unwrap_or_else(|e| panic!("{e}\n{text}"));
                while s.is_turning() {
                    wait(&mut s);
                }
                assert!(s.turn_error.is_none(), "{:?}\n{text}", s.turn_error);
                let now = process.read_vec(address - 16, 64).unwrap();
                let end = 16 + site.size();
                assert!(now[..16] == old[..16] && now[end..] == old[end..], "beside it\n{text}");
                assert_eq!(now == old, !on, "{text}");
                if on && count == 1 {
                    // Long enough for the program to come by.
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
            good += 1;
        }
        assert!(process.is_alive(), "the program ended after {:X} {}", line.address, line.text());
    }
    println!("{good} went on and off, {careful} with a warning were left out, {refused} refused");
}
