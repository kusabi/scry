//! Writes scripts for code of this test's own and turns them on and off. For a program of 32 bits:
//! `crates/session/examples/change.rs`.

use scry_core::Memory;
use scry_core::address::module_at;
use scry_core::change::{By, Game, Halves, Site, bad_name, look, names};
use scry_core::process::{Module, Process, Region};
use scry_core::scan::Progress;
use scry_core::script::{Env, Found, Mistake, Outcome, Ran, Section, Traces, add_to, run, search};
use std::arch::global_asm;
use std::sync::{Arc, Mutex};

fn ours() -> (Process, Vec<Module>) {
    let process = Process::open(std::process::id()).unwrap();
    let modules = process.modules().unwrap();
    (process, modules)
}

fn site(at: u64, by: By, is_long: Option<bool>) -> Result<Site, String> {
    let (process, modules) = ours();
    let has_room = |at| process.has_room(0x2000, at);
    let regions = process.regions();
    let game = Game {
        memory: &process,
        modules: Arc::new(modules),
        regions: &regions,
        is_64: process.is_64,
        has_room: &has_room,
    };
    look(&game, at, by, is_long, &Progress::default())
}

fn go(text: &str, section: Section, before: &Traces, check: bool) -> Result<Outcome, Mistake> {
    let (process, modules) = ours();
    let env = Env { process: &process, modules: &modules, lookup: &|_| None, no_address: &|_| None };
    let mut found = Found::new();
    loop {
        match run(&env, text, section, before, &found, check)? {
            Ran::Done(outcome) => return Ok(outcome),
            Ran::Search(searches) => found.extend(search(&process, &searches, &Progress::default())?),
        }
    }
}

fn whole(halves: &Halves) -> String {
    add_to("", &halves.enable, &halves.disable).unwrap()
}

// Code in this program, so that it is in a module. Each function returns a number that says it ran.
global_asm!(
    ".balign 16",
    // A distance to data, a short jump and a call, all of which have to move.
    "change_all: sub rsp, 40",
    "mov eax, [rip + change_number]",
    "test eax, eax",
    "je 2f",
    "call change_helper",
    "add eax, 1",
    "2: add rsp, 40",
    "ret",
    ".balign 16, 0xcc",
    "change_helper: mov ecx, 0x1234567",
    "add eax, 100",
    "ret",
    ".balign 16, 0xcc",
    // Two that are the same but for what comes later.
    "change_twin: mov eax, 0x7a5b3c1d",
    "xor eax, 0x11223344",
    "add eax, 1",
    "ret",
    ".balign 16, 0xcc",
    "change_other: mov eax, 0x7a5b3c1d",
    "xor eax, 0x11223344",
    "add eax, 2",
    "ret",
    ".balign 16, 0xcc",
    // The loop comes back to its second instruction.
    "change_loop: xor eax, eax",
    "2: inc eax",
    "cmp eax, 0x3105",
    "jne 2b",
    "ret",
    ".balign 16, 0xcc",
    "change_small: ret",
    ".balign 2, 0xcc",
    "nop",
    "mov eax, 5",
    "ret",
    ".balign 16, 0xcc",
    "change_asks: call 2f",
    "2: pop rax",
    "ret",
    ".balign 16, 0xcc",
    "change_tight: nop",
    "2: dec eax",
    "jne 2b",
    "ret",
    ".data",
    "change_number: .long 7",
    ".text",
);

unsafe extern "C" {
    fn change_all() -> u32;
    fn change_twin() -> u32;
    fn change_other() -> u32;
    fn change_loop() -> u32;
    fn change_small() -> u32;
    fn change_asks() -> u32;
    fn change_tight() -> u32;
}

type Code = unsafe extern "C" fn() -> u32;

fn at(code: Code) -> u64 {
    code as usize as u64
}

/// The tests change the same code.
static ALONE: Mutex<()> = Mutex::new(());

/// Turns a script on, sees that the code still does the same and then something more, and turns it off.
fn goes_on_and_off(place: u64, code: Code, site: &Site) {
    let (process, _) = ours();
    let old = process.read_vec(place - 16, 80).unwrap();
    let result = unsafe { code() };
    let mut script = whole(&site.script("test_change"));
    for section in [Section::Enable, Section::Disable] {
        let before = match section {
            Section::Enable => Traces::default(),
            Section::Disable => go(&script, Section::Enable, &Traces::default(), true).unwrap().traces,
        };
        go(&script, section, &before, true).unwrap_or_else(|e| panic!("{e}\n{script}"));
        assert_eq!(process.read_vec(place - 16, 80).unwrap(), old, "a check changes nothing");
    }
    for adds in [false, true] {
        if adds {
            // As a user would: count how often the code runs.
            let new = "cave:\n  pushfq\n  inc dword ptr [test_count]\n  popfq\n";
            script = script.replace("\ncave:\n", &format!("\ntest_count:\n  dd 0\n{new}"));
            let own = format!("alloc(test_count,8,{place:X})\nregistersymbol(test_count)\nlabel(code)");
            script = script.replace("label(code)", &own);
        }
        let on = go(&script, Section::Enable, &Traces::default(), false).unwrap_or_else(|e| panic!("{e}\n{script}"));
        let now = process.read_vec(place - 16, 80).unwrap();
        let end = 16 + site.size();
        assert!(now[..16] == old[..16] && now[end..] == old[end..], "nothing beside it changes\n{script}");
        assert_ne!(now[16..end], old[16..end]);
        assert_eq!(unsafe { code() }, result, "{script}");
        if adds {
            let count = on.registered.iter().find(|r| r.0 == "test_count").unwrap().1;
            assert!(process.read_vec(count, 1).unwrap()[0] >= 1, "the new code ran");
        }
        let off = go(&script, Section::Disable, &on.traces, false).unwrap();
        assert!(off.unregistered.contains(&"test_change".to_string()));
        assert_eq!(process.read_vec(place - 16, 80).unwrap(), old, "all as it was\n{script}");
        let kept = on.registered.iter().find(|r| r.0 == "test_change_old");
        if let Some(kept) = kept {
            // Whoever is inside a call comes back to the new code.
            let has_call = site.warnings.iter().any(|w| w.contains("call"));
            assert_eq!(process.read_vec(kept.1, 1).is_some(), has_call, "its memory is given back");
        }
    }
}

#[test]
fn scripts_lead_to_new_code_and_back() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let start = at(change_all);
    // sub, mov, test, je, call, add: each first in turn.
    let steps = [0, 4, 10, 12, 14, 19];
    for by in [By::Bytes, By::Address] {
        for step in steps {
            let site = site(start + step, by, None).unwrap();
            assert!(site.size() >= 5);
            goes_on_and_off(start + step, change_all, &site);
        }
        let site = site(at(change_loop), by, None).unwrap();
        assert!(site.warnings.iter().any(|w| w.contains("in the middle")), "{:?}", site.warnings);
    }
    assert_eq!(unsafe { change_all() }, 108);
}

#[test]
fn a_long_jump_has_room_too() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let site = site(at(change_twin), By::Bytes, Some(true)).unwrap();
    assert!(site.size() >= 14);
    goes_on_and_off(at(change_twin), change_twin, &site);
    let why = self::site(at(change_all), By::Bytes, Some(true)).err().unwrap();
    assert!(why.contains("within 2 GB"), "{why}");
}

#[test]
fn a_pattern_is_there_only_once() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let twin = site(at(change_twin), By::Bytes, None).unwrap().script("a_name").enable;
    let other = site(at(change_other), By::Bytes, None).unwrap().script("a_name").enable;
    assert!(twin.contains("B8 1D 3C 5B 7A 35 44 33 22 11 83 C0 01)"), "{twin}");
    assert!(other.contains("B8 1D 3C 5B 7A 35 44 33 22 11 83 C0 02)"), "{other}");
    // An address in the code is not looked for: the next build has another one.
    let all = site(at(change_all), By::Bytes, None).unwrap().script("a_name").enable;
    assert!(all.contains(", 48 83 EC 28 8B 05 ?? ?? ?? ??"), "{all}");

    // The same code twice, outside of any module.
    let (process, _) = ours();
    let copy = process.alloc(0x1000, None).unwrap();
    let code: Vec<u8> = (0..40u8).flat_map(|n| [0xb8, n, 0x5a, 0xa5, 0x77]).collect();
    process.write(copy, &code).unwrap();
    let ones = site(copy, By::Bytes, None).err().unwrap_or_default();
    // The vector here is the second.
    assert!(ones.contains("more than once"), "{ones}");
    std::hint::black_box(&code);
    let fixed = site(copy, By::Address, None).unwrap();
    assert!(fixed.warnings[0].contains("somewhere else"));
    process.free(copy).unwrap();
}

#[test]
fn no_script_where_none_is_safe() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let refused = |at: u64, wanted: &str| {
        let why = site(at, By::Address, None).err().unwrap_or_else(|| panic!("not refused: {wanted}"));
        assert!(why.contains(wanted), "{why}");
    };
    refused(at(change_all) + 1, "in the middle of an instruction");
    refused(at(change_small), "no room for a jump");
    refused(at(change_asks), "find out where it stands");
    refused(at(change_tight), "very bytes");
    refused(0x10, "no code at");
    let (_, modules) = ours();
    refused(module_at(at(change_all), &modules).unwrap().base, "no code at");

    // One that is on already.
    let start = at(change_twin);
    let script = whole(&site(start, By::Address, None).unwrap().script("test_first"));
    let on = go(&script, Section::Enable, &Traces::default(), false).unwrap();
    refused(start, "a cheat seems to be on");
    go(&script, Section::Disable, &on.traces, false).unwrap();
    site(start, By::Address, None).unwrap();
}

#[test]
fn a_jump_never_takes_more_than_the_room_for_it() {
    let (process, _) = ours();
    let place = process.alloc(64, None).unwrap();
    process.write(place, &[0x90; 64]).unwrap();
    // As when somebody takes the place out of `alloc`, and the memory is far away.
    let far = place ^ 0x1000_0000_0000;
    let text = format!("{place:X}:\n  jmp {far:X}\n{:X}:\n  nop 2\nback:\n", place + 5);
    for check in [true, false] {
        let e = go(&text, Section::Enable, &Traces::default(), check).unwrap_err();
        assert!(e.line == Some(2) && e.text.contains("14 bytes"), "{e}");
        assert_eq!(process.read_vec(place, 64).unwrap(), [0x90; 64]);
    }
    // Nops say as much, without a place of their own.
    let text = format!("{place:X}:\n  jmp {far:X}\n  nop 2\nback:\n");
    for check in [true, false] {
        let e = go(&text, Section::Enable, &Traces::default(), check).unwrap_err();
        assert!(e.line == Some(2) && e.text.contains("14 bytes"), "{e}");
        assert_eq!(process.read_vec(place, 64).unwrap(), [0x90; 64]);
    }
    // Two such scripts fit into one.
    let halves = site(at(change_twin), By::Bytes, None).unwrap();
    let first = whole(&halves.script("one"));
    let second = halves.script_in("two", &first).enable;
    assert!(second.contains("alloc(cave2, ") && second.contains("jmp return2"), "{second}");
    // With room for it there is nothing wrong.
    let text = format!("{place:X}:\n  jmp {far:X}\n{:X}:\nback:\n", place + 14);
    go(&text, Section::Enable, &Traces::default(), false).unwrap();
}

/// Code of 32 bits, seen from any program.
struct Old(Vec<u8>);

impl Memory for Old {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let at = address.wrapping_sub(0x40_1000) as usize;
        let part = at.checked_add(out.len()).and_then(|end| self.0.get(at..end));
        part.map(|b| out.copy_from_slice(b)).is_some()
    }
}

#[test]
fn code_of_32_bits_and_a_switch() {
    let mut code = vec![0xcc; 0x100];
    // mov eax,[402000]; mov [ecx+8],eax; push 402010; ret
    code[..15].copy_from_slice(&[0xa1, 0, 0x20, 0x40, 0, 0x89, 0x41, 8, 0x68, 0x10, 0x20, 0x40, 0, 0xc3, 0xcc]);
    // inc eax; inc ecx; inc edx; inc ebx; inc esp; ret, and a table that leads to the second and to the last.
    code[0x20..0x26].copy_from_slice(&[0x40, 0x41, 0x42, 0x43, 0x44, 0xc3]);
    for (n, to) in [0x40_1021u32, 0x40_1025].into_iter().enumerate() {
        code[0x80 + 4 * n..][..4].copy_from_slice(&to.to_le_bytes());
    }
    let memory = Old(code);
    let module = Module { name: "old's game.exe".into(), path: String::new(), base: 0x40_0000, size: 0x3000 };
    let regions = [Region { base: 0x40_1000, size: 0x100, writable: false, executable: true, mapped: false }];
    let look = |at, by| {
        let modules = Arc::new(vec![module.clone()]);
        let game = Game { memory: &memory, modules, regions: &regions, is_64: false, has_room: &|_| false };
        look(&game, at, by, None, &Progress::default())
    };
    let first = look(0x40_1000, By::Bytes).unwrap().script("a_name");
    assert!(first.enable.contains("aobscanmodule(a_name, \"old's game.exe\", A1 ?? ?? ?? ??"), "{}", first.enable);
    assert!(first.enable.contains("  reassemble(a_name) // mov eax"), "{}", first.enable);
    assert!(first.disable.contains("readmem(a_name_old, 5)"), "{}", first.disable);
    let second = look(0x40_1005, By::Address).unwrap().script("a_name");
    assert!(second.enable.contains("assert(\"old's game.exe\"+1005, 89 41 08 68)\n"), "{}", second.enable);
    assert!(second.enable.contains("  mov [ecx+8], eax\n"), "{}", second.enable);
    let switch = look(0x40_1020, By::Bytes).unwrap();
    assert!(switch.warnings.len() == 1 && switch.warnings[0].contains("switch"), "{:?}", switch.warnings);
}

#[test]
fn scripts_are_put_into_others() {
    let new = |text| add_to(text, "one\ntwo\n", "three\n");
    assert_eq!(new(" \n").unwrap(), "[ENABLE]\none\ntwo\n\n[DISABLE]\nthree\n");
    assert_eq!(new("[ENABLE]\n\n[DISABLE]\n").unwrap(), "[ENABLE]\none\ntwo\n\n[DISABLE]\nthree\n");
    let old = "// [DISABLE]\n[enable]\na\n{ [DISABLE]\n}\n[Disable]\nb // c";
    let wanted = "// [DISABLE]\n[enable]\na\n{ [DISABLE]\n}\n\none\ntwo\n\n[Disable]\nb // c\n\nthree\n";
    assert_eq!(new(old).unwrap(), wanted);
    for (text, why) in [
        ("[ENABLE]\na\n", "no [DISABLE]"),
        ("[ENABLE]\n{$lua}\n[DISABLE]\n", "ends in Lua"),
        ("[ENABLE]\n[DISABLE]\n{ a", "does not end"),
    ] {
        assert!(new(text).unwrap_err().contains(why), "{text}");
    }
    new("[ENABLE]\n{$lua}\n{$asm}\n[DISABLE]\n").unwrap();
}

#[test]
fn names_that_mean_something_else_are_refused() {
    for bad in ["", "1a", "face", "eax", "a b", "a+b", "ä", "cave", "Return2"] {
        assert!(bad_name(bad).is_some(), "{bad}");
    }
    assert!(names("change_1A2B").iter().all(|n| bad_name(n).is_none()));
}
