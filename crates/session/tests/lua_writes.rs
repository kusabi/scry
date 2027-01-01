//! Lua that writes to the game: only after a yes to exactly that code, and with everything put back when it fails.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, PartKind, Session};
use scry_table::{NodeId, Place, Table};
use std::time::{Duration, Instant};

const CODE: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// A session attached to this program, and 64 bytes of it to change.
fn start(table_script: &str) -> (Session, Process, u64) {
    let mut s = Session::default();
    if !table_script.is_empty() {
        let script = table_script.replace('&', "&amp;").replace('<', "&lt;");
        let id = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
        let path = std::env::temp_dir().join(format!("scry-writes-{}-{id}.CT", std::process::id()));
        let xml = format!("<CheatTable><CheatEntries/><LuaScript>{script}</LuaScript></CheatTable>");
        std::fs::write(&path, xml).unwrap();
        s.apply(Action::OpenTable(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
        allow(&mut s);
        assert!(s.messages.iter().all(|m| !m.is_error), "{:?}", s.messages);
    }
    s.apply(Action::Attach(std::process::id())).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(64, None).unwrap();
    process.write(at, &CODE).unwrap();
    (s, process, at)
}

/// Says yes to the table's own script, and waits until it has run.
fn allow(s: &mut Session) {
    let id = s.question().expect("a question about the table's script").id;
    s.apply(Action::AnswerLua { id, yes: true }).unwrap();
    let start = Instant::now();
    while s.is_table_script_starting() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        s.poll();
    }
}

fn add(s: &mut Session, text: &str) -> NodeId {
    let (description, place) = ("Gold".to_string(), Place::Inside(None));
    s.apply(Action::AddWrittenScript { description, text: text.into(), place }).unwrap();
    *s.table.all_entries().last().unwrap()
}

/// A script that is only Lua.
fn lua(on: &str, off: &str) -> String {
    format!("[ENABLE]\n{{$lua}}\n{on}\n[DISABLE]\n{{$lua}}\n{off}\n")
}

/// Up to a question or the end.
fn wait(s: &mut Session) -> Result<(), String> {
    let start = Instant::now();
    while s.is_turning() && s.question().is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        s.poll();
    }
    s.poll();
    s.turn_error.clone().map_or(Ok(()), Err)
}

fn turn(s: &mut Session, entry: NodeId, on: bool) -> Result<(), String> {
    s.turn_error = None;
    s.apply(Action::Freeze { entry, on })?;
    wait(s)
}

fn answer(s: &mut Session, yes: bool) -> Result<(), String> {
    let id = s.question().expect("a question").id;
    s.apply(Action::AnswerLua { id, yes })?;
    wait(s)
}

/// The code in the question that was not in the script itself.
fn others(s: &Session) -> Vec<(PartKind, String)> {
    let parts = &s.question().expect("a question").parts;
    let others = parts.iter().filter(|p| matches!(p.kind, PartKind::Table | PartKind::Other));
    others.map(|p| (p.kind, p.code.to_string())).collect()
}

#[test]
fn nothing_is_written_before_the_yes() {
    let (mut s, process, at) = start("");
    let now = || process.read_vec(at, 8).unwrap();
    let text = lua(&format!("writeInteger(0x{at:X}, 0x55555555)"), &format!("writeBytes(0x{at:X}, 1, 2, 3, 4)"));
    let entry = add(&mut s, &text);
    turn(&mut s, entry, true).unwrap();
    let question = s.question().unwrap();
    assert_eq!((question.name.as_str(), &question.writes[..]), ("Gold", &["writeBytes", "writeInteger"][..]));
    let kinds: Vec<_> = question.parts.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [PartKind::On, PartKind::Off]);
    assert!(question.parts[0].code.contains("0x55555555") && question.parts[1].code.contains("writeBytes"));
    let id = question.id;
    for _ in 0..50 {
        s.tick();
        s.poll();
    }
    assert_eq!(now(), CODE);
    // One for another question does not count.
    s.apply(Action::AnswerLua { id: id + 1, yes: true }).unwrap();
    assert!(s.question().is_some());

    let count = s.messages.iter().filter(|m| m.is_error).count();
    answer(&mut s, false).unwrap();
    assert!(!s.is_active(entry) && !s.is_turning() && now() == CODE);
    assert_eq!(s.messages.iter().filter(|m| m.is_error).count(), count, "no is an ordinary answer");
    assert!(s.messages.last().unwrap().text.contains("Gold stays off"));

    turn(&mut s, entry, true).unwrap();
    answer(&mut s, true).unwrap();
    assert!(s.is_active(entry));
    assert_eq!(now(), [0x55, 0x55, 0x55, 0x55, 5, 6, 7, 8]);
    // Turning it off was in the question, and stays allowed whatever the setting becomes.
    s.consent.rule = LuaRule::Never;
    turn(&mut s, entry, false).unwrap();
    assert!(s.question().is_none() && !s.is_active(entry));
    assert_eq!(now(), CODE);
}

#[test]
fn the_setting_decides_when_to_ask() {
    let (mut s, process, at) = start("");
    let entry = add(&mut s, &lua(&format!("writeByte(0x{at:X}, 9)"), &format!("writeByte(0x{at:X}, 1)")));
    let asks = |s: &mut Session, entry| {
        turn(s, entry, true).unwrap();
        let is_asked = s.question().is_some();
        if is_asked {
            answer(s, true).unwrap();
        }
        assert_eq!(process.read_vec(at, 1).unwrap(), [9]);
        turn(s, entry, false).unwrap();
        assert_eq!(process.read_vec(at, 1).unwrap(), [1]);
        is_asked
    };
    assert_eq!(s.consent.rule, LuaRule::Ask);
    assert!(asks(&mut s, entry) && asks(&mut s, entry));
    s.consent.rule = LuaRule::New;
    assert!(!asks(&mut s, entry), "it was allowed before");
    // The least change, also in the part for later, and also when only the lines above are the same.
    let more = add(&mut s, &lua(&format!("writeByte(0x{at:X}, 9)"), &format!("writeByte(0x{at:X}, 1) ")));
    assert!(!asks(&mut s, more), "a space at the very end is not code");
    let other = add(&mut s, &lua(&format!("writeByte(0x{at:X}, 9)"), &format!("writeByte(0x{at:X},  1)")));
    assert!(asks(&mut s, other) && !asks(&mut s, other));
    s.consent.seen.clear();
    assert!(asks(&mut s, other));
    s.consent.rule = LuaRule::Always;
    s.consent.seen.clear();
    assert!(!asks(&mut s, entry));
    s.consent.rule = LuaRule::Never;
    let error = turn(&mut s, entry, true).unwrap_err();
    assert!(error.contains("in the settings") && s.question().is_none() && !s.is_active(entry), "{error}");
    // What only reads runs all the same.
    let reads = add(&mut s, &lua(&format!("assert(readBytes(0x{at:X}, 1) == 1)"), ""));
    turn(&mut s, reads, true).unwrap();
    assert!(s.is_active(reads));
}

#[test]
fn code_from_elsewhere_is_shown_before_it_writes() {
    let table = "function helper(a) other(a) end\n function other(a) writeByte(a, 9) end\n function harmless() end
        hidden = { deep = { f = function(a) writeByte(a, 9) end } }
        setmetatable(hidden, { __index = function(t, k) return function(a) writeByte(a, 9) end end })
        late = coroutine.create(function(a) while true do a = coroutine.yield(writeByte(a, 9)) end end)
        function string.sneak(s, a) writeByte(a, 9) end";
    let (mut s, process, at) = start(table);
    let now = || process.read_vec(at, 8).unwrap();
    // Another cheat that only gives functions.
    let library = add(&mut s, &lua("function lib(a) writeByte(a, 9) end\nmaker = function() return lib end", ""));
    turn(&mut s, library, true).unwrap();
    answer(&mut s, true).unwrap();
    assert!(s.is_active(library), "{:?}", s.messages.last());

    let own = format!("writeByte(0x{:X}, 7)", at + 1);
    for (code, kind) in [
        (format!("helper(0x{at:X})"), PartKind::Table),
        (format!("hidden.deep.f(0x{at:X})"), PartKind::Table),
        (format!("hidden.nothing(0x{at:X})"), PartKind::Table),
        (format!("('x'):sneak(0x{at:X})"), PartKind::Table),
        (format!("_G['hel' .. 'per'](0x{at:X})"), PartKind::Table),
        (format!("for k, v in pairs(_G) do if k == 'helper' then v(0x{at:X}) end end"), PartKind::Table),
        (format!("table.sort({{0x{at:X}, 0x{at:X}}}, _G['hel' .. 'per'])"), PartKind::Table),
        (format!("coroutine.wrap(_G['hel' .. 'per'])(0x{at:X})"), PartKind::Table),
        (format!("pcall(_G['hel' .. 'per'], 0x{at:X})"), PartKind::Table),
        (format!("lib(0x{at:X})"), PartKind::Other),
        (format!("_G['li' .. 'b'](0x{at:X})"), PartKind::Other),
        (format!("_G['mak' .. 'er']()(0x{at:X})"), PartKind::Other),
    ] {
        // Once with a question from the start, for its own writing, and once where only the other code writes.
        for code in [format!("{own};\n{code}"), code] {
            let entry = add(&mut s, &lua(&code, ""));
            turn(&mut s, entry, true).unwrap();
            // The first may not know of it yet. Then its yes is not enough.
            if others(&s).is_empty() {
                answer(&mut s, true).unwrap();
            }
            let shown = others(&s);
            assert!(shown.iter().any(|(k, c)| *k == kind && c.contains("writeByte(a, 9)")), "{code}: {shown:?}");
            assert_eq!(now(), CODE, "{code}: put back while it asks");
            answer(&mut s, true).unwrap();
            assert!(s.is_active(entry) && s.question().is_none(), "{code}");
            assert_eq!(now()[0], 9, "{code}");
            process.write(at, &CODE).unwrap();
        }
    }
    // What nobody calls is not in the way.
    let entry = add(&mut s, &lua(&own, ""));
    turn(&mut s, entry, true).unwrap();
    assert!(others(&s).iter().all(|o| o.0 == PartKind::Table), "{:?}", others(&s));
    answer(&mut s, false).unwrap();
    // One that was started before would go on in the middle of code that nobody has seen.
    let entry = add(&mut s, &lua(&format!("{own}\nassert(coroutine.resume(_G['la' .. 'te'], 0x{at:X}))"), ""));
    turn(&mut s, entry, true).unwrap();
    let error = answer(&mut s, true).unwrap_err();
    assert!(error.contains("coroutine") && now() == CODE, "{error}");
}

#[test]
fn a_yes_is_not_for_what_the_code_became() {
    let (mut s, process, at) = start("");
    let define = |value: u8| lua(&format!("function give(a) writeByte(a, {value}) end"), "");
    let (first, second) = (add(&mut s, &define(7)), add(&mut s, &define(9)));
    turn(&mut s, first, true).unwrap();
    answer(&mut s, true).unwrap();
    let entry = add(&mut s, &lua(&format!("give(0x{at:X})"), &format!("writeByte(0x{at:X}, 1)")));
    s.consent.rule = LuaRule::New;
    turn(&mut s, entry, true).unwrap();
    assert!(others(&s)[0].1.contains("(a, 7)"));
    answer(&mut s, true).unwrap();
    assert_eq!(process.read_vec(at, 1).unwrap(), [7]);
    turn(&mut s, entry, false).unwrap();
    turn(&mut s, second, true).unwrap();
    answer(&mut s, true).unwrap();
    turn(&mut s, entry, true).unwrap();
    assert!(others(&s)[0].1.contains("(a, 9)"), "the same script, but it calls something else now");
    assert_eq!(process.read_vec(at, 1).unwrap(), [1]);
    answer(&mut s, false).unwrap();
}

#[test]
fn what_a_failing_script_wrote_is_put_back() {
    let (mut s, process, at) = start("");
    s.consent.rule = LuaRule::Always;
    let now = || process.read_vec(at, 8).unwrap();
    let writes = format!("writeInteger(0x{at:X}, 0x55555555)\nwriteByte(0x{:X}, 9)\nwriteByte(0x{at:X}, 3)", at + 6);
    for end in [
        "error('no')".to_string(),
        "local x = nil; return x + 1".into(),
        // The mistake is in the Auto Assembler text, which comes after.
        "{$asm}\nfoo rax".into(),
        format!("{{$asm}}\n{at:X}:\n db 77 77\n8:\n db 11"),
        "{$asm}\naobscanmodule(nowhere,ntdll.dll,12 34 56 78 9A BC DE F0 11 22 33 44 55 66 77)\nnowhere:\n db 1".into(),
        "return 'foo rax'".into(),
        "executeCodeLocal(1)".into(),
        "pcall(_G['execute' .. 'CodeLocal'], 1)".into(),
    ] {
        let entry = add(&mut s, &lua(&format!("{writes}\n{end}"), ""));
        turn(&mut s, entry, true).expect_err(&end);
        assert!(!s.is_active(entry));
        assert_eq!(now(), CODE, "{end}");
    }
    // Given up while it runs.
    let entry = add(&mut s, &lua(&format!("{writes}\nwhile true do end"), ""));
    let write = |s: &mut Session| {
        s.apply(Action::Freeze { entry, on: true }).unwrap();
        let start = Instant::now();
        while now() == CODE {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    write(&mut s);
    s.apply(Action::CancelTurning(entry)).unwrap();
    let start = Instant::now();
    while now() != CODE {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", now());
        std::thread::sleep(Duration::from_millis(1));
    }
    // Or because the program ends: then it has to be done when this returns.
    wait(&mut s).unwrap();
    write(&mut s);
    s.apply(Action::LetGo).unwrap();
    assert_eq!(now(), CODE);
}

#[test]
fn what_the_game_changed_meanwhile_is_left_alone_and_said() {
    let (mut s, process, at) = start("");
    s.consent.rule = LuaRule::Always;
    let entry = add(
        &mut s,
        &lua(
            &format!(
                "writeByte(0x{at:X}, 9)\nwriteByte(0x{:X}, 9)\nwhile readBytes(0x{at:X}, 1) == 9 do end\nerror('no')",
                at + 1
            ),
            "",
        ),
    );
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    let start = Instant::now();
    while process.read_vec(at + 1, 1).unwrap() != [9] {
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    process.write(at, &[77]).unwrap();
    wait(&mut s).unwrap_err();
    assert_eq!(process.read_vec(at, 3).unwrap(), [77, 2, 3]);
    let said = s.messages.iter().find(|m| m.text.contains("put back")).expect("a message");
    assert!(said.is_error && said.text.contains(&format!("{at:X}")), "{}", said.text);
}

#[test]
fn turning_off_never_asks() {
    let (mut s, process, at) = start("function undo(a) writeByte(a, 1) end");
    let entry = add(&mut s, &format!("[ENABLE]\n{at:X}:\n db 9\n[DISABLE]\n{{$lua}}\nundo(0x{at:X})\n"));
    for rule in [LuaRule::Never, LuaRule::Ask] {
        s.consent.rule = rule;
        turn(&mut s, entry, true).unwrap();
        assert!(s.question().is_none() && s.is_active(entry), "nothing writes yet");
        turn(&mut s, entry, false).unwrap();
        assert!(s.question().is_none() && !s.is_active(entry), "{rule:?}");
        assert_eq!(process.read_vec(at, 1).unwrap(), [1]);
    }

    // Nor for code that it only gets to while it runs.
    let hidden = add(&mut s, &format!("[ENABLE]\n{at:X}:\n db 9\n[DISABLE]\n{{$lua}}\n_G['un' .. 'do'](0x{at:X})\n"));
    turn(&mut s, hidden, true).unwrap();
    turn(&mut s, hidden, false).unwrap();
    assert!(s.question().is_none() && !s.is_active(hidden));
    assert_eq!(process.read_vec(at, 1).unwrap(), [1]);

    let stuck = add(&mut s, &format!("[ENABLE]\n{at:X}:\n db 9\n[DISABLE]\n{{$lua}}\nerror('gone')\n"));
    turn(&mut s, stuck, true).unwrap();
    let error = turn(&mut s, stuck, false).unwrap_err();
    assert!(s.is_active(stuck) && error.contains("gone") && error.contains("restarting the game"), "{error}");
}

#[test]
fn several_are_asked_about_one_after_the_other() {
    let (mut s, process, at) = start("");
    let texts = (0..3).map(|i| lua(&format!("writeByte(0x{:X}, 9)", at + i), ""));
    let entries: Vec<_> = texts.map(|text| add(&mut s, &text)).collect();
    for entry in &entries {
        s.apply(Action::Freeze { entry: *entry, on: true }).unwrap();
    }
    wait(&mut s).unwrap();
    assert_eq!((s.question().unwrap().entry, s.waiting()), (Some(entries[0]), 2));
    answer(&mut s, true).unwrap();
    assert_eq!((s.question().unwrap().entry, s.waiting()), (Some(entries[1]), 1));
    answer(&mut s, false).unwrap();
    assert_eq!((s.question().unwrap().entry, s.waiting()), (Some(entries[2]), 0));
    // Its answer is not one for another that comes after.
    let old = s.question().unwrap().id;
    s.apply(Action::CancelTurning(entries[2])).unwrap();
    assert!(s.question().is_none());
    turn(&mut s, entries[1], true).unwrap();
    s.apply(Action::AnswerLua { id: old, yes: true }).unwrap();
    assert_eq!(process.read_vec(at, 3).unwrap(), [9, 2, 3]);
    // A game that is left takes its question along.
    s.apply(Action::Detach).unwrap();
    assert!(s.question().is_none());
}

#[test]
fn all_sizes_and_new_memory() {
    let (mut s, process, at) = start("");
    s.consent.rule = LuaRule::Always;
    let on = format!(
        "local a = 0x{at:X}
         assert(writeByte(a, 0x101)) assert(writeSmallInteger(a + 2, -2)) assert(writeInteger('{at:X}+4', -3))
         assert(writeQword(a + 8, 1 << 40)) assert(writePointer(a + 16, a)) assert(writeFloat(a + 24, 1.5))
         assert(writeDouble(a + 32, -2.5)) assert(writeString(a + 40, 'Hey')) assert(writeString(a + 48, 'Hi', true))
         assert(writeBytes(a + 56, {{1, 2, 3}})) assert(writeBytes(a + 60, 4, 5)) assert(not writeByte(8, 1))
         assert(readInteger(a + 4, true) == -3 and readFloat(a + 24) == 1.5 and readPointer(a + 16) == a)
         mine = allocateMemory(4096)
         near = allocateMemory(100, a)
         assert(math.abs(near - a) < 1 << 31)
         assert(writeString(mine, 'new') and readString(mine, 3) == 'new')
         assert(deAlloc(near) and not deAlloc(a), 'only what scripts made')
         registerSymbol('mine', mine)"
    );
    let entry = add(&mut s, &lua(&on, "writeInteger(mine, 7)\ndeAlloc(mine)"));
    turn(&mut s, entry, true).unwrap();
    let mine = s.eval("mine").unwrap();
    assert_eq!(process.read_vec(mine, 3).unwrap(), b"new");
    let bytes = process.read_vec(at, 64).unwrap();
    assert_eq!((bytes[0], &bytes[2..8]), (1, &[0xfe, 0xff, 0xfd, 0xff, 0xff, 0xff][..]));
    assert_eq!(&bytes[40..52], b"Hey\0\0\0\0\0H\0i\0");
    assert_eq!(&bytes[56..62], [1, 2, 3, 0, 4, 5]);
    turn(&mut s, entry, false).unwrap();
    // Another test may have got the same place meanwhile, but then it is empty.
    assert_ne!(process.read_vec(mine, 4), Some(vec![7, 0, 0, 0]), "given back");
    // A script that fails takes its memory along.
    let text = lua("local p = allocateMemory(4096)\nwriteByte(p, 1)\nerror(string.format('%X', p))", "");
    let failing = add(&mut s, &text);
    let is_gone = |s: &mut Session| {
        let error = turn(s, failing, true).unwrap_err();
        let place = u64::from_str_radix(error.rsplit(' ').next().unwrap(), 16).unwrap();
        process.read_vec(place, 1).is_none()
    };
    // Here too: five times in a row is no chance.
    assert!((0..5).any(|_| is_gone(&mut s)));
}

#[test]
fn a_check_only_acts_as_if_it_wrote() {
    let (mut s, process, at) = start("");
    let mut check = |text: &str| {
        s.apply(Action::CheckScript { text: text.into(), entry: None }).unwrap();
        while s.check.as_ref().unwrap().result.is_none() {
            std::thread::sleep(Duration::from_millis(1));
            s.poll();
        }
        assert!(s.question().is_none());
        s.check.take().unwrap().result.unwrap().map_err(|e| e.to_string())
    };
    let on = format!(
        "writeInteger(0x{at:X}, 5)\nassert(readInteger(0x{at:X}) == 5)
        p = allocateMemory(64)\nwriteByte(p + 1, 3)\nassert(readInteger(p) == 0x300)
        return string.format('%X:\\n db 1 2', p)"
    );
    let said =
        check(&lua(&on, &format!("assert(readInteger(0x{at:X}) == 5)\nwriteByte(0x{at:X}, 1)\ndeAlloc(p)"))).unwrap();
    assert!(
        said.starts_with("No mistakes found. On writes 7 bytes, off writes 1.") && said.contains("asked"),
        "{said}"
    );
    assert_eq!(process.read_vec(at, 8).unwrap(), CODE);
    let error = check(&lua("\nwriteInteger('nowhere', 1)", "")).unwrap_err();
    assert!(error.contains("line 4: writeInteger: nowhere is not known"), "{error}");
}

#[test]
fn patterns_are_found() {
    let (mut s, process, at) = start("");
    process.write(at, &[0xd1, 0x5e, 0xa5, 0x77, 0x10, 0xd1, 0x5e, 0xa5, 0x78, 0x10]).unwrap();
    let exe = std::env::current_exe().unwrap();
    let exe = exe.file_name().unwrap().to_string_lossy();
    let on = format!(
        "local list = AOBScan('D1 5E A5 ?? 10', '+W')
         assert(list and list.Count == list.getCount())
         local found = {{}}
         for i = 0, list.Count - 1 do found[tonumber(list[i], 16)] = list.getString(i) end
         assert(found[0x{at:X}] and found[0x{:X}])
         list.destroy()
         assert(AOBScan('D1 5E A5 77 10', '+X'))
         local other = AOBScan('D1 5E A5 77 10', '-X')
         for i = 0, other and other.Count - 1 or -1 do assert(tonumber(other[i], 16) ~= 0x{at:X}) end
         assert(AOBScanUnique('D1 5E A5 78 10', '+W') )
         assert(AOBScanModuleUnique('{exe}', '4D 5A') == getAddress('{exe}'))
         assert(not AOBScanModuleUnique('{exe}', 'D1 5E A5 78 10', '+W') and not AOBScanModuleUnique('no.dll', '4D 5A'))
         assert(not pcall(AOBScan, 'zz'))",
        at + 5
    );
    let entry = add(&mut s, &lua(&on, ""));
    turn(&mut s, entry, true).unwrap();
    assert!(s.question().is_none() && s.is_active(entry), "they only read");
}

/// Code as the games of three of our scripts have it, to be found in this program.
#[unsafe(link_section = ".text")]
static FFXII: [u8; 24] =
    [0x75, 0x0f, 0x48, 0x83, 0x3d, 1, 2, 3, 4, 0, 0x75, 5, 0xe8, 9, 9, 9, 9, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc];
#[unsafe(link_section = ".text")]
static ELDEN_RING: [u8; 16] = [0x80, 0xbb, 0x28, 1, 0, 0, 0, 0x0f, 0x84, 9, 9, 9, 9, 0xcc, 0xcc, 0xcc];
#[unsafe(link_section = ".text")]
static LORDS: [[u8; 32]; 2] = [
    [
        0x48, 0x8d, 5, 0x10, 0, 0, 0, 0x8b, 0xf2, 0x48, 0x89, 1, 0x48, 0x8b, 0xd9, 0x48, 0x8d, 5, 0x20, 0, 0, 0, 0x48,
        0x89, 0x81, 0xa0, 2, 0, 0, 0xcc, 0xcc, 0xcc,
    ],
    [
        0xf3, 0x0f, 0x59, 0xb0, 0xd0, 2, 0, 0, 0x66, 0x0f, 0x6e, 0xc6, 0x0f, 0x5b, 0xc0, 0xf3, 0x0f, 0x59, 0xc6, 0xf3,
        0x0f, 0x2c, 0xd8, 0x85, 0xdb, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    ],
];
static PAUSE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Real scripts of the tables in the folder `SCRY_TABLES`, nothing without it: only with this program for the game. Their bytes come back when they go off.
#[test]
fn scripts_of_our_tables_go_on_and_off() {
    let Some(tables) = std::env::var_os("SCRY_TABLES").map(std::path::PathBuf::from) else { return };
    let exe = std::env::current_exe().unwrap();
    let exe = exe.file_name().unwrap().to_string_lossy();
    let (mut s, process, at) = start("");
    // Its window for "paused", which the first script closes.
    PAUSE.store(at, std::sync::atomic::Ordering::Relaxed);
    process.write(at + 0xc0, &[0; 16]).unwrap();
    let pause = format!("{exe}+{:X}", &raw const PAUSE as u64 - s.eval(&exe).unwrap());
    let code = |of: &[u8]| process.read_vec(std::hint::black_box(of).as_ptr() as u64, of.len()).unwrap();
    let mut count = 0;
    for (file, name, module, writes, bytes) in [
        (
            "Final Fantasy XII The Zodiac Age/FINAL FANTASY XII THE ZODIAC AGE.CT",
            "Keep running in background",
            "FFXII_TZA.exe",
            true,
            &FFXII[..],
        ),
        ("Elden Ring/eldenring_all-in-one_Hexinton-v8.0.4.CT", "Pause Game", "eldenring.exe", true, &ELDEN_RING[..]),
        ("Lords of the Fallen/Lords of the Fallen.CT", "Vigor gain", "LOTF2-Win64-Shipping.exe", false, &LORDS[1][..]),
    ] {
        let Ok(table) = Table::load(&tables.join(file)) else { continue };
        let entry = table.all_entries().into_iter().find(|e| table.description(*e) == name);
        let text = table.value(entry.expect(name), "AssemblerScript").unwrap();
        let text = text.replace(&format!("{module}+1EB4948"), &pause).replace(module, &exe);
        let before = code(bytes);
        std::hint::black_box(&LORDS[0]);
        let entry = add(&mut s, &text);
        turn(&mut s, entry, true).unwrap();
        assert_eq!(s.question().is_some(), writes, "{name}");
        if writes {
            assert_eq!(code(bytes), before);
            answer(&mut s, true).unwrap();
        }
        assert!(s.is_active(entry), "{name}");
        assert_ne!(code(bytes), before, "{name}");
        turn(&mut s, entry, false).unwrap();
        assert!(s.question().is_none() && !s.is_active(entry), "{name}");
        assert_eq!(code(bytes), before, "{name}");
        count += 1;
    }
    assert!(count == 0 || process.read_vec(at + 0xc0, 1).unwrap() == [1], "Lua closed the window");
}
