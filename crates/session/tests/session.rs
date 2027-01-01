//! Runs against this test's own process.

use scry_core::Memory;
use scry_core::scan::{Kind, Options, Test};
use scry_core::value::Number;
use scry_session::{Action, Against, CHANGED_ON_DISK, EntryKind, FieldChange, GLOBALS, GlobalChange, LuaRule, Session};
use scry_table::{Place, Table, TableText};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::time::{Duration, Instant};

fn attached() -> Session {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    s
}

fn wait(s: &mut Session) {
    let start = Instant::now();
    while s.scan.progress().is_some() || s.references.is_running() || s.is_turning() {
        assert!(start.elapsed() < Duration::from_secs(60), "took too long");
        std::thread::sleep(Duration::from_millis(5));
        s.poll();
    }
}

fn add(s: &mut Session, address: String, place: Place) -> scry_table::NodeId {
    let before = s.table.all_entries();
    let (description, var_type) = ("new".into(), "4 Bytes".into());
    s.apply(Action::AddAddress { address, description, var_type, place }).unwrap();
    s.table.all_entries().into_iter().find(|e| !before.contains(e)).unwrap()
}

fn peek(at: &i32) -> i32 {
    unsafe { std::ptr::read_volatile(at) }
}

#[test]
fn find_change_and_freeze_a_value() {
    let mut s = attached();
    let mut hp = Box::new(1_122_334i32);
    let at = &raw const *hp as u64;
    let kind = Kind::Number { kind: Number::Int, big_endian: false };
    let options = Options { kind, ..Default::default() };
    s.apply(Action::FirstScan(options, Test::Unknown)).unwrap();
    wait(&mut s);
    let first = s.scan.results.as_ref().unwrap().len();
    *hp -= 34;
    std::hint::black_box(&mut hp);
    s.apply(Action::NextScan(Test::DecreasedBy("34".into()))).unwrap();
    wait(&mut s);
    s.apply(Action::SaveScan).unwrap();
    wait(&mut s);
    s.apply(Action::NextScanAgainst(Against::Saved, Test::Unchanged)).unwrap();
    wait(&mut s);
    s.apply(Action::NextScanAgainst(Against::First, Test::DecreasedBy("34".into()))).unwrap();
    wait(&mut s);
    s.apply(Action::NextScan(Test::Exact("1122300".into()))).unwrap();
    wait(&mut s);
    let found = s.scan.results.as_ref().unwrap();
    assert!(found.len() < 20 && first > 10_000);
    assert!(found.get(0, 100).iter().any(|h| h.0 == at));
    // Both what it was at the last scan and at the first are still known.
    let was = |r: &scry_core::scan::Results| r.value_at(at).map(|v| i32::from_le_bytes(v.try_into().unwrap()));
    assert_eq!((was(found), was(s.scan.first.as_ref().unwrap())), (Some(1_122_300), Some(1_122_334)));
    s.apply(Action::UndoScan).unwrap();
    assert!(s.scan.can_undo());

    let entry = add(&mut s, format!("{at:X}"), Place::Inside(None));
    assert_eq!(s.read_value(entry).as_deref(), Some("1122300"));
    s.apply(Action::SetValue { entry, text: "-5".into() }).unwrap();
    assert_eq!(peek(&hp), -5);
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    s.apply(Action::SetValue { entry, text: "7".into() }).unwrap();
    s.apply(Action::WriteMemory { address: at, bytes: vec![1, 0, 0, 0] }).unwrap();
    s.tick();
    assert_eq!(peek(&hp), 7);
    s.apply(Action::RemoveEntries(vec![entry])).unwrap();
    s.apply(Action::WriteMemory { address: at, bytes: vec![1, 0, 0, 0] }).unwrap();
    s.tick();
    assert_eq!(peek(&hp), 1);
    s.apply(Action::WriteMemory { address: at, bytes: vec![9, 0, 0, 0] }).unwrap();
    s.apply(Action::UndoWrite).unwrap();
    assert_eq!(peek(&hp), 1);
}

#[test]
fn pointers_and_children() {
    let mut s = attached();
    let inner = Box::new([10i32, 20, 30]);
    let outer = Box::new([0u64, &raw const *inner as u64]);
    let parent = add(&mut s, format!("{:X}", &raw const *outer as u64), Place::Inside(None));
    let address = s.table.value(parent, "Address").unwrap();
    let offsets = vec!["4".into()];
    s.apply(Action::SetAddress { entry: parent, address: format!("{address}+8"), offsets }).unwrap();
    assert_eq!(s.read_value(parent).as_deref(), Some("20"));
    let child = add(&mut s, "+4".into(), Place::Inside(Some(parent)));
    assert_eq!(s.read_value(child).as_deref(), Some("30"));
    let lost = add(&mut s, "+4".into(), Place::Inside(None));
    assert!(s.address(lost).is_err());
}

#[test]
fn symbols_may_not_loop() {
    let xml = "<CheatTable><UserdefinedSymbols><SymbolEntry><Name>one</Name><Address>two+1</Address></SymbolEntry>\
        <SymbolEntry><Name>two</Name><Address>one+1</Address></SymbolEntry>\
        <SymbolEntry><Name>Party</Name><Address>400000</Address></SymbolEntry></UserdefinedSymbols></CheatTable>";
    let mut s = Session::default();
    s.table = Table::parse(xml).unwrap();
    assert_eq!(s.eval("party+10"), Ok(0x400010));
    assert!(s.eval("one").is_err());
}

#[test]
fn a_file_changed_elsewhere_is_not_overwritten() {
    let path = std::env::temp_dir().join(format!("scry-test-{}.CT", std::process::id()));
    let mut s = Session::default();
    let save = |overwrite| Action::SaveTable { path: path.clone(), overwrite };
    s.apply(save(false)).unwrap();
    s.apply(Action::AddGroup { description: "g".into(), place: Place::Inside(None) }).unwrap();
    assert!(s.table.is_changed());
    s.apply(save(false)).unwrap();
    assert!(!s.table.is_changed());
    std::fs::write(&path, "<CheatTable/>").unwrap();
    assert_eq!(s.apply(save(false)), Err(CHANGED_ON_DISK.into()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "<CheatTable/>");
    s.apply(save(true)).unwrap();
    s.apply(Action::OpenTable(path.clone())).unwrap();
    assert_eq!(s.kind(s.table.entries(None)[0]), EntryKind::Group);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn comments_are_found_by_address() {
    let mut s = attached();
    let at = s.modules[0].base + 0x1000;
    let set = |comment: &str| Action::SetComment { address: at, comment: comment.into(), header: String::new() };
    s.apply(set("one")).unwrap();
    s.apply(set("two")).unwrap();
    let comments = s.comments();
    assert_eq!((comments.len(), comments[&at].comment.as_str()), (1, "two"));
    assert!(s.table.comments()[0].address.ends_with("\"+1000"));
}

#[test]
fn references_to_code_that_is_called() {
    let mut s = attached();
    let base = s.modules[0].base;
    // The program's entry point is called or jumped over by nothing, so look for any busy target instead.
    let process = s.process.clone().unwrap();
    let mut d = scry_core::code::Disassembler::new(process.is_64, s.modules.clone());
    let call = d.lines(&*process, base + 0x1000, 4000).into_iter().find(|l| {
        l.is_branch && l.bytes[0] == 0xe8 && scry_core::address::module_at(l.target.unwrap(), &s.modules).is_some()
    });
    let call = call.expect("a test program calls something");
    s.apply(Action::FindReferences(call.target.unwrap())).unwrap();
    wait(&mut s);
    assert!(s.references.found.contains(&call.address));
}

#[test]
fn a_script_turns_on_and_off() {
    let mut s = attached();
    let process = s.process.clone().unwrap();
    let at = process.alloc(64, None).unwrap();
    // mov eax,[rcx]; sub eax,1; ret
    let code = [0x8b, 0x01, 0x83, 0xe8, 0x01, 0xc3];
    process.write(at, &code).unwrap();
    let place = Place::Inside(None);
    s.apply(Action::AddScript { description: "No damage".into(), place }).unwrap();
    let script = s.table.entries(None)[0];
    let mut change = s.entry_change(script);
    change.description = "Damage".into();
    change.script = format!(
        "[ENABLE]\naobscanregion(hit,{at:X},{:X},83 E8 01 C3)\nalloc(factor,4,hit)\nregistersymbol(hit factor)\n\
         factor:\n  dd 7\nhit:\n  db 83 E8 00\n[DISABLE]\nhit:\n  db 83 E8 01\nunregistersymbol(hit factor)\ndealloc(factor)",
        at + 64
    );
    s.apply(Action::EditEntry { entry: script, change: Box::new(change.clone()) }).unwrap();
    assert_eq!(s.entry_change(script), change);
    s.apply(Action::CheckScript { text: change.script.clone(), entry: None }).unwrap();
    while s.check.as_ref().unwrap().result.is_none() {
        std::thread::sleep(Duration::from_millis(5));
        s.poll();
    }
    let checked = s.check.as_ref().unwrap().result.clone();
    assert_eq!(checked, Some(Ok("No mistakes found. On writes 7 bytes, off writes 3.".into())));
    assert_eq!(process.read_vec(at, 6).unwrap(), code);

    // An entry inside it uses a name that only exists while the script is on.
    let factor = add(&mut s, "factor".into(), Place::Inside(Some(script)));
    assert_eq!(s.read_value(factor), None);
    s.apply(Action::Freeze { entry: script, on: true }).unwrap();
    wait(&mut s);
    assert!(s.is_active(script));
    assert_eq!(s.read_value(factor).as_deref(), Some("7"));
    assert_eq!(process.read_vec(at + 4, 1).unwrap(), [0]);
    // Changing the text meanwhile does not change the way back.
    s.apply(Action::SetScript { entry: script, text: "nonsense".into() }).unwrap();
    s.apply(Action::Freeze { entry: script, on: false }).unwrap();
    assert!(!s.is_active(script));
    assert_eq!(process.read_vec(at, 6).unwrap(), code);
    assert_eq!(s.read_value(factor), None);
}

#[test]
fn the_editor_changes_an_entry_in_one_step() {
    let mut s = attached();
    let entry = add(&mut s, "10".into(), Place::Inside(None));
    let old = s.table.to_xml();
    let mut change = s.entry_change(entry);
    s.apply(Action::EditEntry { entry, change: Box::new(change.clone()) }).unwrap();
    assert_eq!(s.table.to_xml(), old, "saving without a change changes nothing");
    let target = Box::new([0i64, 0x1122_3344]);
    let pointer = Box::new(&raw const *target as u64);
    change.address = format!("{:X}", &raw const *pointer as u64);
    change.offsets = vec!["8".into()];
    change.var_type = "4 Byte Big Endian".into();
    change.hex = true;
    change.color = Some([1, 2, 3]);
    assert_eq!(s.place_of(entry, &change).unwrap(), &raw const target[1] as u64);
    s.apply(Action::EditEntry { entry, change: Box::new(change.clone()) }).unwrap();
    assert_eq!(s.entry_change(entry), change);
    assert_eq!(s.read_value(entry).as_deref(), Some("44332211"));
    s.apply(Action::Undo).unwrap();
    assert_eq!(s.table.to_xml(), old);
}

fn table_with_script(script: &str) -> Session {
    let script = script.replace('&', "&amp;").replace('<', "&lt;");
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<CheatTable CheatEngineTableVersion=\"52\">\n  <CheatEntries/>\n  \
         <LuaScript>{script}</LuaScript>\n</CheatTable>\n"
    );
    let name = std::thread::current().name().unwrap().to_string();
    let path = std::env::temp_dir().join(format!("scry-{}-{name}.CT", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let mut s = Session::default();
    s.apply(Action::OpenTable(path.clone())).unwrap();
    std::fs::remove_file(path).unwrap();
    allow(&mut s);
    s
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

#[test]
fn a_table_script_names_places_that_move() {
    let hp = Box::new(77i32);
    let pointer = Box::new(&raw const *hp as u64);
    let at = &raw const *pointer as u64;
    let mut s = table_with_script(&format!(
        "local t = createTimer(nil, false)
         t.Interval = 60000
         t.OnTimer = function()
           local a = readQword({at}) -- a number
           if not a then return end
           registerSymbol('TI_hp', a, true)
           setComment(a, 'int')
           assert(readInteger('TI_hp') == 77 and readBytes(a, 4, true)[1] == 77 and getAddressSafe('nothing') == nil)
           local m = createMemoryStream()
           saveTable(m)
           assert(byteTableToString(m.read(m.Size)):find('<LuaScript>', 1, true))
           print(process, getAddressList().Count)
         end
         t.Enabled = true"
    ));
    assert!(s.messages.iter().all(|m| !m.is_error), "{:?}", s.messages);
    s.tick();
    assert!(s.eval("TI_hp").is_err());
    s.apply(Action::Attach(std::process::id())).unwrap();
    wait_for(&mut s, |s| s.messages.iter().any(|m| m.text.starts_with("Table script")));
    let hp_at = &raw const *hp as u64;
    assert_eq!(s.eval("ti_hp"), Ok(hp_at), "{:?}", s.messages);
    assert_eq!(s.comments()[&hp_at].comment, "int");
    // The way the Object Viewer writes a place inside something a pointer leads to.
    assert_eq!(s.eval(&format!("[{:X}+8]+4", at - 8)), Ok(hp_at + 4));
    assert!(s.messages.last().unwrap().text.ends_with(".exe\t0"));
    assert!(!s.table.is_changed(), "what the script says is not an edit");
    // What the user says at the same place wins.
    s.apply(Action::SetComment { address: hp_at, comment: "mine".into(), header: String::new() }).unwrap();
    assert_eq!(s.comments()[&hp_at].comment, "mine");
}

#[test]
fn a_changed_table_script_starts_over_also_after_undo() {
    let mut s = table_with_script("registerSymbol('TL_a', 1000, true)");
    s.apply(Action::SetTableText { part: TableText::LuaScript, text: "registerSymbol('TL_b', 2000, true)".into() })
        .unwrap();
    s.tick();
    allow(&mut s);
    assert_eq!((s.eval("TL_b"), s.eval("TL_a").is_err()), (Ok(2000), true), "{:?}", s.messages);
    s.apply(Action::Undo).unwrap();
    s.tick();
    allow(&mut s);
    assert_eq!((s.eval("TL_a"), s.eval("TL_b").is_err()), (Ok(1000), true), "{:?}", s.messages);
    s.apply(Action::SetTableText { part: TableText::LuaScript, text: String::new() }).unwrap();
    s.tick();
    assert!(s.eval("TL_a").is_err() && !s.table.to_xml().contains("LuaScript"));
}

#[test]
fn a_table_script_has_no_files_nor_programs() {
    for (script, says) in [
        ("io.open('x', 'w')", "needs io"),
        ("os.execute('calc')", "needs os"),
        ("writeBytes(4096, 1)", "attach to a game first"),
        ("require('x')", "needs require"),
        ("load('x')", "needs load"),
        ("saveTable('x.CT')", "cannot write files"),
        ("while true do end", "too long"),
    ] {
        let s = table_with_script(script);
        let last = s.messages.iter().rfind(|m| m.is_error).unwrap_or_else(|| panic!("{script} went through"));
        assert!(last.text.contains(says), "{script}: {}", last.text);
        assert!(!last.is_asked, "it runs by itself");
    }
}

fn wait_for(s: &mut Session, is_so: impl Fn(&Session) -> bool) {
    let start = Instant::now();
    while !is_so(s) {
        assert!(start.elapsed() < Duration::from_secs(30), "{:?}", s.messages);
        std::thread::sleep(Duration::from_millis(2));
        s.tick();
    }
}

/// The number it counts up, with a timer that goes on in the game.
fn counting(at: u64) -> String {
    format!(
        "writeInteger({at}, 5)
         local t = createTimer(nil, false)
         t.Interval = 10
         t.OnTimer = function() if readInteger({at}) then writeInteger({at}, readInteger({at}) + 1) end end
         t.Enabled = true"
    )
}

#[test]
fn a_table_script_asks_first_and_then_writes() {
    let number = Box::new(AtomicI32::new(1));
    let now = || number.load(Relaxed);
    let open = |s: &mut Session, name: &str| {
        let path = std::env::temp_dir().join(format!("scry-asks-{name}-{}.CT", std::process::id()));
        let script = counting(number.as_ptr() as u64);
        std::fs::write(&path, format!("<CheatTable><CheatEntries/><LuaScript>{script}</LuaScript></CheatTable>"))
            .unwrap();
        s.apply(Action::OpenTable(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
    };
    let mut s = attached();
    open(&mut s, "no");
    let question = s.question().unwrap();
    assert!(question.parts[0].code.contains("createTimer") && question.writes.contains(&"writeInteger"));
    assert!(!question.is_timer);
    std::thread::sleep(Duration::from_millis(50));
    s.tick();
    assert_eq!(now(), 1, "nothing runs before the answer");
    let id = question_id(&s);
    s.apply(Action::AnswerLua { id, yes: false }).unwrap();
    s.tick();
    assert_eq!((now(), s.question().is_none()), (1, true));

    open(&mut s, "yes");
    allow(&mut s);
    wait_for(&mut s, |_| now() > 7);
    // It goes on in the next game, and ends with its table.
    s.apply(Action::Detach).unwrap();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let then = now();
    wait_for(&mut s, |_| now() > then + 2);
    s.apply(Action::NewTable).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let then = now();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(10));
        s.tick();
    }
    assert_eq!(now(), then);
}

#[test]
fn the_setting_decides_about_a_table_script() {
    for (rule, runs) in [(LuaRule::Always, true), (LuaRule::Never, false)] {
        let mut s = attached();
        s.consent.rule = rule;
        let number = Box::new(AtomicI32::new(1));
        let text = format!("writeInteger({}, 2)", number.as_ptr() as u64);
        s.apply(Action::SetTableText { part: TableText::LuaScript, text }).unwrap();
        if runs {
            wait_for(&mut s, |_| number.load(Relaxed) == 2);
        } else {
            wait_for(&mut s, |s| s.messages.iter().any(|m| m.text.contains("does not run, by your settings")));
            assert_eq!(number.load(Relaxed), 1);
        }
        assert!(s.question().is_none());
    }
}

/// What it names is there for the cheat that it turns on.
#[test]
fn a_table_script_can_turn_on_a_cheat() {
    let mut s = attached();
    let number = Box::new(AtomicI32::new(1));
    let text = "[ENABLE]\nTS_place:\n dd 9\n[DISABLE]\n".to_string();
    let (description, place) = ("Nine".to_string(), Place::Inside(None));
    s.apply(Action::AddWrittenScript { description, text, place }).unwrap();
    let text = format!(
        "registerSymbol('TS_place', {})\ngetAddressList()[0].Active = true\nprint(getAddressList()[0].Active)",
        number.as_ptr() as u64
    );
    s.apply(Action::SetTableText { part: TableText::LuaScript, text }).unwrap();
    wait_for(&mut s, |s| s.question().is_some());
    allow(&mut s);
    wait_for(&mut s, |s| s.messages.iter().any(|m| m.text == "Table script: true"));
    assert_eq!(number.load(Relaxed), 9);
}

fn question_id(s: &Session) -> u64 {
    s.question().unwrap().id
}

fn field(offset: i64, var_type: &str, size: u32, name: &str) -> FieldChange {
    FieldChange { offset, var_type: var_type.into(), size, description: name.into(), ..Default::default() }
}

#[test]
fn fields_are_made_changed_and_removed_in_one_step_each() {
    let mut s = Session::default();
    let structure = || "Player".to_string();
    let fields = |s: &Session| s.table.fields(s.find_structure("Player").unwrap());
    let new = field(0x10, "4 Bytes", 4, "health");
    s.apply(Action::EditField { structure: structure(), field: None, change: new }).unwrap();
    let change = field(0x20, "Float", 4, "speed");
    s.apply(Action::EditField { structure: structure(), field: None, change }).unwrap();
    let node = fields(&s)[0].node;
    let change = FieldChange { points_to: Some("Weapon".into()), ..field(0x30, "Pointer", 8, "weapon") };
    s.apply(Action::EditField { structure: structure(), field: Some(node), change }).unwrap();
    let all = fields(&s);
    let shown: Vec<_> = all.iter().map(|f| (f.offset, f.description.as_str(), f.child.as_deref())).collect();
    assert_eq!(shown, [(0x20, "speed", None), (0x30, "weapon", Some("Weapon"))], "in the order of their places");
    s.apply(Action::RemoveField(node)).unwrap();
    assert_eq!(fields(&s).len(), 1);
    s.apply(Action::Undo).unwrap();
    s.apply(Action::Undo).unwrap();
    assert_eq!(fields(&s)[0].offset, 0x10);
    s.apply(Action::Undo).unwrap();
    s.apply(Action::Undo).unwrap();
    assert!(s.table.structures().is_empty(), "the type came with its first field");
}

#[test]
fn globals_are_made_changed_and_removed_in_one_step_each() {
    let mut s = attached();
    let places = Box::new([5i32, 6]);
    let at = |i: usize| &raw const places[i] as u64;
    let change = |name: &str, i: usize, comment: &str| GlobalChange {
        name: name.into(),
        address: Some(format!("{:X}", at(i))),
        var_type: "4 Bytes".into(),
        comment: comment.into(),
    };
    let globals = |s: &Session| {
        let group = s.table.entries(None).into_iter().find(|e| s.table.description(*e) == GLOBALS);
        group.map_or(Vec::new(), |g| s.table.entries(Some(g)))
    };
    let says = |s: &mut Session, i| s.comments().get(&at(i)).map(|c| c.comment.clone());
    s.apply(Action::EditGlobal { entry: None, change: change("party", 0, "Party*") }).unwrap();
    let entry = globals(&s)[0];
    assert_eq!((says(&mut s, 0).as_deref(), s.read_value(entry).as_deref()), (Some("Party*"), Some("5")));
    s.apply(Action::EditGlobal { entry: Some(entry), change: change("team", 1, "Team*") }).unwrap();
    assert_eq!(
        (s.table.description(entry).as_str(), says(&mut s, 0), says(&mut s, 1).as_deref()),
        ("team", None, Some("Team*"))
    );
    s.apply(Action::RemoveGlobal(entry)).unwrap();
    assert_eq!((globals(&s).len(), says(&mut s, 1)), (0, None));
    s.apply(Action::Undo).unwrap();
    s.apply(Action::Undo).unwrap();
    assert_eq!((s.table.description(entry).as_str(), says(&mut s, 0).as_deref()), ("party", Some("Party*")));
    s.apply(Action::Undo).unwrap();
    assert!(s.table.entries(None).is_empty(), "the group came with its first global");
}

#[test]
fn renaming_a_type_reaches_everything_that_names_it() {
    let mut s = attached();
    let places = Box::new([0i32; 2]);
    let at = |i: usize| &raw const places[i] as u64;
    let change = FieldChange { points_to: Some("Enemy".into()), ..field(8, "Pointer", 8, "target") };
    s.apply(Action::EditField { structure: "Player".into(), field: None, change }).unwrap();
    s.apply(Action::EditField { structure: "Enemy".into(), field: None, change: field(0, "Float", 4, "") }).unwrap();
    let (comment, header) = ("Enemy*\nthe Enemy we look at".to_string(), String::new());
    s.apply(Action::SetComment { address: at(0), comment, header }).unwrap();
    let (comment, header) = (String::new(), "void Enemy::Hit(Enemy* self, EnemyKind k)".to_string());
    s.apply(Action::SetComment { address: at(1), comment, header }).unwrap();
    let structure = s.find_structure("Enemy").unwrap();
    assert!(s.apply(Action::RenameStructure { structure, name: "Player".into() }).is_err(), "taken");
    s.apply(Action::RenameStructure { structure, name: "Foe".into() }).unwrap();
    let child = |s: &Session| s.table.fields(s.find_structure("Player").unwrap())[0].child.clone();
    assert_eq!(child(&s).as_deref(), Some("Foe"));
    assert_eq!(s.comments()[&at(0)].comment, "Foe*\nthe Enemy we look at");
    assert_eq!(s.comments()[&at(1)].header, "void Foe::Hit(Foe* self, EnemyKind k)");
    s.apply(Action::Undo).unwrap();
    assert_eq!((child(&s).as_deref(), &*s.comments()[&at(0)].comment), (Some("Enemy"), "Enemy*\nthe Enemy we look at"));
}

#[test]
fn several_changes_are_all_or_nothing() {
    let mut s = Session::default();
    let add = |name: &str| Action::AddStructure { name: name.into() };
    s.apply(Action::Together(vec![add("A"), add("B")])).unwrap();
    assert!(s.apply(Action::Together(vec![add("C"), add("A")])).is_err());
    assert_eq!(s.table.structures().len(), 2);
    assert_eq!(s.unnamed(2), ["Unnamed 1", "Unnamed 2"]);
    s.apply(Action::Undo).unwrap();
    assert!(s.table.structures().is_empty());

    // Also more than there are steps to undo, and what was done before can still be undone.
    s.apply(add("before")).unwrap();
    let many = |last: &str| (0..100).map(|i| add(&format!("S{i}"))).chain([add(last)]).collect();
    s.apply(Action::Together(many("last"))).unwrap();
    assert_eq!(s.table.structures().len(), 102);
    s.apply(Action::Undo).unwrap();
    assert_eq!(s.table.structures().len(), 1);
    assert!(s.apply(Action::Together(many("before"))).is_err());
    assert_eq!(s.table.structures().len(), 1);
    s.apply(Action::Undo).unwrap();
    assert!(s.table.structures().is_empty());
}

#[test]
fn pointers_to_a_value_are_found_and_used() {
    use std::sync::atomic::{AtomicU64, Ordering};
    /// The fixed place in the program.
    static ROOT: AtomicU64 = AtomicU64::new(0);
    let gold = Box::new([0i32, 0, 0, 0, 0, 0, 4321]);
    let player = Box::new([0u64, 0, &raw const *gold as u64]);
    ROOT.store(&raw const *player as u64, Ordering::SeqCst);
    let at = &raw const gold[6] as u64;

    let mut s = attached();
    let entry = add(&mut s, format!("{at:X}"), Place::Inside(None));
    assert_eq!(s.last_pointer(entry), None);
    s.apply(Action::FindPointers { name: "gold".into(), target: at, settings: Default::default() }).unwrap();
    let start = Instant::now();
    while s.pointers.progress().is_some() {
        assert!(start.elapsed() < Duration::from_secs(60), "took too long");
        std::thread::sleep(Duration::from_millis(5));
        s.poll();
    }
    let root = ROOT.as_ptr() as u64;
    let found = s.pointers.kept.clone().unwrap();
    let root = scry_core::address::describe(root, &s.modules);
    let way = found.all.iter().find(|w| w.address() == root && w.offsets == [0x10, 0x18]).expect("the way there");

    s.apply(Action::AddPointer { like: s.entry_change(entry), way: way.clone() }).unwrap();
    let all = s.table.entries(None);
    assert_eq!((all.len(), s.table.description(all[1]).as_str()), (2, "new"));
    assert_eq!((s.address(all[1]), s.read_value(all[1])), (Ok(at), Some("4321".into())));
    assert!(s.table.value(all[1], "Address").unwrap().contains("\"+"), "says the module, not a bare number");
    assert_eq!(s.last_pointer(all[1]), Some(&raw const player[2] as u64));
    s.apply(Action::Undo).unwrap();
    assert_eq!(s.table.entries(None).len(), 1, "one step to undo");
}

/// Not a test: a game for the next one, that can end.
#[test]
#[ignore]
fn game() {
    std::thread::sleep(std::time::Duration::from_secs(60));
}

#[test]
fn scripts_that_are_on_are_not_lost_unasked() {
    let code = Box::new([1u8, 2, 3, 4]);
    let at = code.as_ptr() as u64;
    let now = || unsafe { std::ptr::read_volatile(at as *const [u8; 4]) };
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let add = |s: &mut Session, name: &str, place, text: String| {
        let before = s.table.all_entries();
        s.apply(Action::AddScript { description: name.into(), place }).unwrap();
        let entry = s.table.all_entries().into_iter().find(|e| !before.contains(e)).unwrap();
        s.apply(Action::SetScript { entry, text }).unwrap();
        entry
    };
    // The second changes what the first wrote, so only the reverse order puts everything back.
    let first = add(
        &mut s,
        "First",
        Place::Inside(None),
        format!("[ENABLE]\n{at:X}:\n db 11 12\n[DISABLE]\n{at:X}:\n db 1 2\n"),
    );
    let inside = Place::Inside(Some(first));
    let second = add(&mut s, "Second", inside, format!("[ENABLE]\n{at:X}:\n db 21\n[DISABLE]\n{at:X}:\n db 11\n"));
    let names = |s: &Session, action: Action| s.would_lose(&action).into_iter().map(|l| l.1).collect::<Vec<_>>();
    let all = [Action::Detach, Action::Attach(1), Action::NewTable, Action::OpenTable("x".into()), Action::LetGo];
    assert!(all.iter().all(|a| s.would_lose(a).is_empty()), "none is on");
    let both = |s: &mut Session| {
        for entry in [first, second] {
            s.apply(Action::Freeze { entry, on: true }).unwrap();
        }
        assert_eq!(now(), [0x21, 0x12, 3, 4]);
    };
    both(&mut s);
    for action in all.iter().cloned().chain([Action::RemoveEntries(vec![first])]) {
        assert_eq!(names(&s, action), ["First", "Second"]);
    }
    assert_eq!(names(&s, Action::RemoveEntries(vec![second])), ["Second"]);
    assert!(names(&s, Action::Undo).is_empty(), "undoes the text of the second");
    s.apply(Action::TurnOff(vec![first, second])).unwrap();
    assert_eq!(now(), [1, 2, 3, 4]);

    // Left on without their entries, they can still be turned off.
    both(&mut s);
    s.apply(Action::RemoveEntries(vec![first])).unwrap();
    assert_eq!(names(&s, Action::LetGo), ["First", "Second"]);
    s.apply(Action::TurnOff(vec![first, second])).unwrap();
    assert_eq!(now(), [1, 2, 3, 4]);

    // Undo and redo can take one away too.
    s.apply(Action::Undo).unwrap();
    s.apply(Action::Freeze { entry: second, on: true }).unwrap();
    assert_eq!(names(&s, Action::Redo), ["Second"]);
    s.apply(Action::Undo).unwrap();
    assert_eq!(names(&s, Action::Undo), ["Second"]);
    s.apply(Action::Undo).unwrap();
    assert_eq!(names(&s, Action::Detach), ["Second"], "it is called so without its entry");
    s.apply(Action::TurnOff(vec![second])).unwrap();
    assert_eq!(now(), [0x11, 2, 3, 4], "what it found there");

    // One that fails stays on, and so do those turned on before it.
    s.apply(Action::NewTable).unwrap();
    let good =
        add(&mut s, "Good", Place::Inside(None), format!("[ENABLE]\n{at:X}:\n db 11\n[DISABLE]\n{at:X}:\n db 1\n"));
    let bad =
        add(&mut s, "Bad", Place::Inside(None), "[ENABLE]\nalloc(mem,16)\n[DISABLE]\nnowhere:\n db nothing\n".into());
    for entry in [good, bad] {
        s.apply(Action::Freeze { entry, on: true }).unwrap();
    }
    let error = s.apply(Action::TurnOff(vec![good, bad])).unwrap_err();
    assert!(error.starts_with("Bad: "), "{error}");
    assert_eq!(names(&s, Action::Detach), ["Good", "Bad"]);
    s.apply(Action::TurnOff(vec![good])).unwrap();
    assert_eq!(now(), [1, 2, 3, 4]);
}

#[test]
fn a_game_that_ended_has_nothing_to_turn_off() {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    let mut child = command.args(["game", "--exact", "--ignored"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut s = Session::default();
    s.apply(Action::Attach(child.id())).unwrap();
    s.apply(Action::AddScript { description: "Script".into(), place: Place::Inside(None) }).unwrap();
    let entry = s.table.all_entries()[0];
    s.apply(Action::SetScript { entry, text: "[ENABLE]\nalloc(mem,16)\n[DISABLE]\n".into() }).unwrap();
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    assert_eq!(s.would_lose(&Action::Detach).len(), 1);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(s.would_lose(&Action::Detach).is_empty());
}

#[test]
fn searching_scripts_wait_in_the_background() {
    let mut s = attached();
    let process = s.process.clone().unwrap();
    let at = process.alloc(64, None).unwrap();
    let code = [0x8b, 0x01, 0x83, 0xe8, 0x01, 0xc3];
    process.write(at, &code).unwrap();
    let now = || process.read_vec(at, 6).unwrap();
    let script = |s: &mut Session, name: &str, text: String| {
        let before = s.table.all_entries();
        s.apply(Action::AddScript { description: name.into(), place: Place::Inside(None) }).unwrap();
        let entry = s.table.all_entries().into_iter().find(|e| !before.contains(e)).unwrap();
        s.apply(Action::SetScript { entry, text }).unwrap();
        entry
    };
    let end = at + 64;
    let first = script(
        &mut s,
        "First",
        format!(
            "[ENABLE]\naobscanregion(hit,{at:X},{end:X},83 E8 01)\nregistersymbol(hit)\nhit+2:\n db 0\n\
             [DISABLE]\naobscanregion(back,{at:X},{end:X},83 E8 00)\nback+2:\n db 1\nunregistersymbol(hit)"
        ),
    );
    // Needs a name that the first one gives.
    let second = script(&mut s, "Second", "[ENABLE]\nhit+3:\n db CC\n[DISABLE]\nhit+3:\n db C3".into());
    let value = add(&mut s, "hit+3".into(), Place::Inside(None));
    let turn = |s: &mut Session, on: bool| {
        for entry in [first, second] {
            s.apply(Action::Freeze { entry, on }).unwrap();
        }
    };

    // Nothing is collected before the next poll, however fast the search was.
    turn(&mut s, true);
    s.apply(Action::Freeze { entry: value, on: true }).unwrap();
    s.apply(Action::Freeze { entry: first, on: true }).unwrap();
    assert!([first, second, value].iter().all(|e| s.turning(*e).is_some() && !s.is_active(*e)));
    assert_eq!(now(), code);
    wait(&mut s);
    assert!([first, second, value].iter().all(|e| s.is_active(*e)), "{:?}", s.messages);
    assert_eq!(now(), [0x8b, 0x01, 0x83, 0xe8, 0, 0xcc]);
    assert_eq!(s.messages.iter().filter(|m| m.text == "First is on").count(), 1, "a second click does nothing");
    s.apply(Action::Freeze { entry: value, on: false }).unwrap();
    s.apply(Action::TurnOff(vec![first, second])).unwrap();
    assert!(s.turning(second).is_none() && s.turning(first).is_some(), "only the first one searches");
    wait(&mut s);
    assert_eq!((now(), s.turn_error.take()), (code.to_vec(), None));

    // Each of these ends it, with nothing changed.
    let ends = [
        Action::CancelTurning(first),
        Action::RemoveEntries(vec![first]),
        Action::LetGo,
        Action::Detach,
        Action::NewTable,
    ];
    for end in ends {
        s.apply(Action::Freeze { entry: first, on: true }).unwrap();
        assert!(s.turning(first).is_some());
        let is_undone = matches!(end, Action::RemoveEntries(_));
        let is_detached = matches!(end, Action::Detach);
        s.apply(end.clone()).unwrap();
        assert!(!s.is_turning(), "{end:?}");
        std::thread::sleep(Duration::from_millis(20));
        s.poll();
        assert_eq!(now(), code, "{end:?}");
        if is_undone {
            s.apply(Action::Undo).unwrap();
        } else if is_detached {
            s.apply(Action::Attach(std::process::id())).unwrap();
        }
    }

    // One that finds nothing does not keep the next one from its turn.
    let lost = script(&mut s, "Lost", format!("[ENABLE]\naobscanregion(no,{at:X},{end:X},12 34 56)\n[DISABLE]"));
    let last = script(&mut s, "Last", format!("[ENABLE]\n{at:X}:\n db 90\n[DISABLE]"));
    s.apply(Action::Freeze { entry: lost, on: true }).unwrap();
    s.apply(Action::Freeze { entry: last, on: true }).unwrap();
    assert!(!s.is_active(last));
    wait(&mut s);
    assert!(!s.is_active(lost) && s.is_active(last));
    assert!(s.messages.iter().any(|m| m.is_error && m.text.starts_with("Lost: line 2: the code for no was not found")));
}

#[test]
fn a_running_search_can_be_cancelled_and_frozen_values_are_held() {
    let mut s = attached();
    let mut hp = Box::new(5i32);
    let entry = add(&mut s, format!("{:X}", &raw const *hp as u64), Place::Inside(None));
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    s.apply(Action::AddScript { description: "All".into(), place: Place::Inside(None) }).unwrap();
    let script = s.table.entries(None)[1];
    s.apply(Action::SetScript { entry: script, text: "[ENABLE]\naobscan(a,12 ?? 34 ?? 56 ?? 78 9A BC)\n".into() })
        .unwrap();
    s.apply(Action::Freeze { entry: script, on: true }).unwrap();
    assert!(s.turning(script).is_some());
    *hp = 1;
    std::hint::black_box(&mut hp);
    s.tick();
    assert_eq!(peek(&hp), 5);
    s.apply(Action::CancelTurning(script)).unwrap();
    assert!(!s.is_turning() && !s.is_active(script));
}

#[test]
fn a_name_belongs_to_one_script() {
    let mut s = Session::default();
    let add = |s: &mut Session, text: &str| {
        let (description, place) = ("Gold".to_string(), Place::Inside(None));
        s.apply(Action::AddWrittenScript { description, text: text.into(), place }).unwrap();
        *s.table.all_entries().last().unwrap()
    };
    let first = add(&mut s, "[ENABLE]\nregistersymbol(Gold_at other)\nalloc(free_one,8)\n[DISABLE]\n");
    let lua = add(&mut s, "{$lua}\nregisterSymbol(\"in_lua\", 1)\n");
    for (name, own, wanted) in [
        ("gold_at", None, "\"Gold\" in the table"),
        ("other", None, "in the table"),
        ("in_lua", None, "in the table"),
        ("face", None, "a number"),
        ("gold", Some((lua, "gold_old: nop")), "this script"),
    ] {
        let why = s.name_problem(name, own).unwrap_or_default();
        assert!(why.contains(wanted), "{name}: {why}");
    }
    assert_eq!(s.name_problem("free_one", None), None);
    assert_eq!(s.name_problem("gold_at", Some((first, ""))), None, "its own script may lose it");
    assert_eq!(s.free_name("other", None), "other_2");
}

#[test]
fn a_table_script_can_make_up_types() {
    let path = std::env::temp_dir().join(format!("scry-custom-{}.CT", std::process::id()));
    let script = "if not getCustomType('Member') then
           registerCustomTypeLua('Member', 1, function(index, address)
             return address ~= 0 and index == 1 and 'Ashe (1)' or '#' .. index
           end, function() return { 0 } end, false, true)
           registerCustomTypeLua('Slow', 1, function() while true do end end)
           registerCustomTypeLua('Wrong', 1, function() error('no') end)
         end
         local e = getStructure(0).Element[0]
         assert(getStructureCount() == 1 and e.Vartype == vtCustom and e.CustomTypeName == 'Member')";
    let xml = format!(
        "<CheatTable><CheatEntries/><Structures><Structure Name=\"Character\"><Elements><Element Offset=\"4\" \
         Vartype=\"Custom\" Bytesize=\"1\" Customtype=\"Member\" Description=\"name\"/></Elements></Structure>\
         </Structures><LuaScript>{script}</LuaScript></CheatTable>"
    );
    std::fs::write(&path, xml).unwrap();
    let mut s = Session::default();
    s.apply(Action::OpenTable(path.clone())).unwrap();
    std::fs::remove_file(path).unwrap();
    allow(&mut s);
    assert!(s.messages.iter().all(|m| !m.is_error), "{:?}", s.messages);
    let party = Box::new([1u8, 12]);
    let at = |i: usize| &raw const party[i] as u64;
    assert_eq!(s.custom_value("Member", at(0)), None, "no game");
    s.apply(Action::Attach(std::process::id())).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    s.tick();
    let value = |name: &str, at| s.custom_value(name, at);
    assert_eq!(value("Member", at(0)).as_deref(), Some("Ashe (1)"));
    assert_eq!(value("Member", at(1)).as_deref(), Some("#12"));
    assert_eq!(value("Member", 8).as_deref(), Some("??"));
    assert_eq!(value("Wrong", at(0)).as_deref(), Some("??"));
    assert_eq!(value("Nobody", at(0)), None);
    let start = Instant::now();
    for _ in 0..50 {
        value("Slow", at(0));
    }
    assert!(start.elapsed() < Duration::from_secs(1), "one that never ends is asked once");
    // Another type does not keep the name of the old one.
    let node = s.find_structure("Character").unwrap();
    let old = s.table.fields(node).remove(0);
    assert_eq!(old.custom.as_deref(), Some("Member"));
    let change = field(4, "Byte", 1, "name");
    s.apply(Action::EditField { structure: "Character".into(), field: Some(old.node), change }).unwrap();
    assert_eq!(s.table.fields(node)[0].custom, None);
}
