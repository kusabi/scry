//! Scripts, pointer scans, objects, functions, traces and settings, on the testbed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]

mod common;

use common::{Engine, ask, attach, status};
use scry_protocol::*;
use scry_testbed::Testbed;
use std::time::{Duration, Instant};

/// Asks until `done` gives something.
fn until<T>(what: &str, mut done: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(got) = done() {
            return got;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

macro_rules! reply {
    ($kind:ident, $engine:expr, $request:expr) => {
        match ask($engine, $request) {
            Reply::$kind(got) => got,
            other => panic!("{other:?}"),
        }
    };
}

fn script(engine: &Engine, name: &str, text: &str) -> u64 {
    let (description, text) = (name.into(), Some(text.into()));
    reply!(AddScript, engine, Request::AddScript { description, text, parent: None, before: None })
}

fn turned(engine: &Engine, id: u64, on: bool) {
    ask(engine, Request::SetFrozen { id, frozen: on });
    let state = if on { GroupState::On } else { GroupState::Off };
    until("turning the script", || {
        let status = status(engine);
        let error = status.messages.iter().find(|m| m.error);
        assert!(error.is_none(), "{error:?}");
        status.groups.iter().find(|g| g.id == id && g.state == state && g.turning.is_none()).map(|_| ())
    });
}

#[test]
#[ignore = "needs the testbed"]
fn a_script_is_written_for_code_checked_and_turned_on_and_off() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let address = Address(testbed.address("tick"));
    ask(&engine, Request::Script(ScriptDo::Study { address, by_bytes: false }));
    let study = until("writing the script", || {
        reply!(Study, &engine, Request::Study).filter(|s| s.script.is_some() || s.problem.is_some())
    });
    let written = study.script.expect("a script");
    let id = script(&engine, "Change the tick", &written.text);
    let of = TextOf::Script { id };
    assert_eq!(reply!(Text, &engine, Request::Text { of }), written.text);

    ask(&engine, Request::Script(ScriptDo::Check { text: written.text.clone(), of: Some(TextOf::Script { id }) }));
    let check =
        until("checking", || reply!(ScriptCheck, &engine, Request::ScriptCheck).filter(|c| c.progress.is_none()));
    assert_eq!(check.problem, None);
    assert!(check.good.is_some());

    let bytes = |engine: &Engine| engine.read_memory(address, 5).unwrap();
    let before = bytes(&engine);
    turned(&engine, id, true);
    assert_ne!(bytes(&engine), before);
    assert_eq!(status(&engine).scripts_on, ["Change the tick"]);
    testbed.is_well();
    turned(&engine, id, false);
    assert_eq!(bytes(&engine), before);
    testbed.is_well();

    ask(&engine, Request::Script(ScriptDo::Check { text: "[ENABLE]\nfoo bar\n[DISABLE]\n".into(), of: None }));
    let check =
        until("checking", || reply!(ScriptCheck, &engine, Request::ScriptCheck).filter(|c| c.progress.is_none()));
    assert!(check.problem.is_some());
    assert_eq!(check.line, Some(2));
}

#[test]
#[ignore = "needs the testbed"]
fn lua_asks_before_it_writes_and_the_console_answers() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let gold = testbed.address("gold");
    let text = format!("[ENABLE]\n{{$lua}}\nwriteInteger(0x{gold:X}, 777)\n{{$asm}}\n[DISABLE]\n");
    let id = script(&engine, "Much gold", &text);
    ask(&engine, Request::SetFrozen { id, frozen: true });
    let question = until("the question", || status(&engine).question);
    assert_eq!(question.name, "Much gold");
    assert!(question.parts.iter().any(|p| p.code.contains("writeInteger")));
    let value = || u32::from_le_bytes(engine.read_memory(Address(gold), 4).unwrap()[..4].try_into().unwrap());
    assert_ne!(value(), 777);
    ask(&engine, Request::Script(ScriptDo::AnswerQuestion { question: question.id, yes: true }));
    until("the write", || (value() == 777).then_some(()));

    ask(&engine, Request::Script(ScriptDo::RunLua { code: format!("return readInteger(0x{gold:X}) + 1") }));
    let console = until("the console", || Some(reply!(Console, &engine, Request::Console)).filter(|c| !c.running));
    assert_eq!(console.lines.last().unwrap().text, "778");

    ask(&engine, Request::Script(ScriptDo::RunLua { code: "return inputQuery('Gold', 'How much?', '5')".into() }));
    let asked = until("the box", || status(&engine).lua_box);
    assert_eq!((asked.text.as_str(), asked.input.as_deref()), ("How much?", Some("5")));
    let button = Some(asked.buttons[0].result);
    ask(&engine, Request::Script(ScriptDo::AnswerBox { question: asked.id, button, text: "12".into() }));
    let console = until("the console", || Some(reply!(Console, &engine, Request::Console)).filter(|c| !c.running));
    assert_eq!(console.lines.last().unwrap().text, "12");
}

#[test]
#[ignore = "needs the testbed"]
fn ways_to_a_value_are_found_listed_compared_and_added() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let target = |testbed: &Testbed| {
        let root = format!("[[{:X}]+10]+8", testbed.address("chain_root"));
        reply!(Resolve, &engine, Request::Resolve { address: root })
    };
    let settings =
        PointerSettings { depth: 2, reach: "40".into(), starts: PointerStarts::NotWindows, ends: vec!["8".into()] };
    let address = Some(target(&testbed));
    ask(&engine, Request::Pointer(PointerDo::Find { entry: None, address, kind: ValueType::Int, settings }));
    let rows = Rows { from: 0, count: 100 };
    let view = || reply!(Pointers, &engine, Request::Pointers(rows));
    let found = until("the search", || Some(view()).filter(|v| v.progress.is_none() && v.total > 0));
    let way = |view: &PointersView| view.rows.iter().position(|r| r.offsets == ["10", "8"]);
    let at = way(&found).unwrap_or_else(|| panic!("{found:?}"));
    assert_eq!(found.rows[at].value.as_deref(), Some("4242"));

    testbed.tell("move");
    testbed.is_well();
    let aim = PointerAim::Value { value: "4242".into() };
    ask(&engine, Request::Pointer(PointerDo::Compare { aim }));
    let left = until("comparing", || Some(view()).filter(|v| v.progress.is_none() && v.before.is_some()));
    assert!(way(&left).is_some());

    let wish = PointerWish { length: Some(2), offsets: vec!["10".into(), "8".into()], ..Default::default() };
    ask(&engine, Request::Pointer(PointerDo::List { wish }));
    let listed = until("listing", || Some(view()).filter(|v| !v.arranging));
    assert!(listed.count >= 1 && listed.rows.iter().all(|r| r.offsets == ["10", "8"]));
    ask(&engine, Request::Pointer(PointerDo::Add { rows: vec![0] }));
    let status = status(&engine);
    assert_eq!(status.entries[0].value.as_deref(), Some("4242"));
    assert_eq!(status.entries[0].address, Some(target(&testbed)));
}

#[test]
#[ignore = "needs the testbed"]
fn objects_have_types_fields_and_globals() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let way = format!("[{:X}]", testbed.address("chain_root"));
    let look = |type_name: Option<&str>| {
        let type_name = type_name.map(String::from);
        reply!(LookAt, &engine, Request::LookAt { ways: vec![way.clone()], type_name, size: None })
    };
    let guessed = look(None);
    let line = guessed.lines.iter().find(|l| l.offset == 0x10).unwrap();
    assert_eq!((line.kind.as_str(), line.field), ("Pointer", None));
    assert!(line.leads.is_some());

    let change = FieldEdit {
        offset: "10".into(),
        name: "next".into(),
        kind: "Pointer".into(),
        size: 8,
        points_to: Some(String::new()),
    };
    ask(&engine, Request::Object(ObjectDo::AddType { name: "Node".into() }));
    ask(&engine, Request::Object(ObjectDo::EditField { of: "Node".into(), field: None, change, global: None }));
    let known = look(Some("Node"));
    let line = known.lines.iter().find(|l| l.offset == 0x10).unwrap();
    assert!(line.field.is_some());
    assert_eq!((line.name.as_str(), line.type_name.as_deref()), ("next", Some("Unnamed 1")));

    // The second object of the chain is of the type that was made for it, which gets a field now.
    let value =
        FieldEdit { offset: "8".into(), name: "value".into(), kind: "8 Bytes".into(), size: 8, points_to: None };
    ask(
        &engine,
        Request::Object(ObjectDo::EditField { of: "Unnamed 1".into(), field: None, change: value, global: None }),
    );
    let follow = |levels: usize, turned: &[(&str, bool)]| {
        let turned = turned.iter().map(|(field, on)| (format!("{way}{field}"), *on)).collect();
        let wish = Follow { way: way.clone(), type_name: "Node".into(), levels, turned, once: true };
        reply!(Follow, &engine, Request::Follow(wish))
    };
    let all = follow(1, &[]);
    assert_eq!((all.len(), all[0].lines[0].to, all[1].level), (2, Some(1), 1));
    assert_eq!(all[1].way, format!("[{way}+10]"));
    assert_eq!(all[1].lines[0].line.values[0].as_deref(), Some("4242"));
    let closed = follow(1, &[("+10", false)]);
    assert!(closed.len() == 1 && closed[0].lines[0].leads);
    assert_eq!(follow(0, &[("+10", true)]).len(), 2);

    let change = GlobalEdit {
        name: "chain".into(),
        address: format!("{:X}", testbed.address("chain_root")),
        type_name: Some("Node".into()),
        pointer: true,
        kind: String::new(),
        note: "Where it starts".into(),
    };
    ask(&engine, Request::Object(ObjectDo::EditGlobal { id: None, change }));
    let all = reply!(Known, &engine, Request::Known);
    let global = &all.globals[0];
    assert_eq!((global.name.as_str(), global.type_name.as_deref(), global.pointer), ("chain", Some("Node"), true));
    assert_eq!(global.note, "Where it starts");
    let node = all.types.iter().find(|t| t.name == "Node").unwrap();
    assert!(node.way.is_some());

    // A type that an edit makes goes with it in one step.
    let root = |types: usize| {
        let all = reply!(Known, &engine, Request::Known);
        assert_eq!(all.types.len(), types);
        all.globals.into_iter().next().unwrap()
    };
    let edit = |type_name: &str| GlobalEdit {
        name: "chain".into(),
        address: String::new(),
        type_name: Some(type_name.into()),
        pointer: true,
        kind: String::new(),
        note: "Where it starts".into(),
    };
    let id = Some(root(2).id);
    ask(&engine, Request::Object(ObjectDo::EditGlobal { id, change: edit("Made") }));
    assert_eq!(root(3).type_name.as_deref(), Some("Made"));
    ask(&engine, Request::UndoTable);
    assert_eq!(root(2).type_name.as_deref(), Some("Node"));
    ask(&engine, Request::Object(ObjectDo::EditGlobal { id, change: edit("Unknown") }));
    let untyped = root(2);
    let change =
        FieldEdit { offset: "8".into(), name: "value".into(), kind: "4 Bytes".into(), size: 4, points_to: None };
    ask(&engine, Request::Object(ObjectDo::EditField { of: "First".into(), field: None, change, global: id }));
    let typed = root(3);
    assert_eq!((typed.type_name.as_deref(), typed.pointer, &typed.note), (Some("First"), true, &untyped.note));
    assert_eq!((&typed.way, &typed.name), (&untyped.way, &untyped.name));
    ask(&engine, Request::UndoTable);
    assert_eq!(root(2).type_name, untyped.type_name);

    let add = ObjectDo::AddPlace { way: format!("{way}+10"), name: "next".into(), kind: "Pointer".into(), size: 8 };
    ask(&engine, Request::Object(add));
    let entry = status(&engine).entries.into_iter().find(|e| e.description == "next").expect("the new entry");
    assert_eq!(entry.offsets.len(), 1);

    let wish = FindValue { way, kind: ValueType::Int, value: "4242".into(), levels: 2, within: None };
    let paths = reply!(FindValue, &engine, Request::FindValue(wish));
    assert!(paths.iter().any(|p| p.offsets == [0x10, 8]), "{paths:?}");
}

#[test]
#[ignore = "needs the testbed"]
fn functions_know_what_calls_them() {
    let testbed = Testbed::start();
    let engine = attach(&testbed);
    let (callee, caller) = (Address(testbed.address("callee")), Address(testbed.address("caller")));
    let header = Some("void Testbed::callee(int a)\nAdds one".to_string());
    ask(&engine, Request::SetComment { address: callee, comment: None, header });
    let all = reply!(Functions, &engine, Request::Functions);
    assert_eq!(
        (all[0].name.as_str(), all[0].note.as_str(), all[0].address),
        ("Testbed::callee", "Adds one", Some(callee))
    );
    let found = until("the callers", || {
        Some(reply!(Connections, &engine, Request::Connections { address: callee })).filter(|c| c.progress.is_none())
    });
    assert!(found.callers.iter().any(|c| c.address == caller), "{found:?}");
    let calls = until("the calls", || {
        Some(reply!(Connections, &engine, Request::Connections { address: caller })).filter(|c| c.progress.is_none())
    });
    assert_eq!(calls.calls[0].name.as_deref(), Some("Testbed::callee"));
}

#[test]
#[ignore = "needs the testbed"]
fn a_trace_shows_what_a_thread_did() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    let wish = TraceWish {
        from: Address(testbed.address("outer")),
        most: "200".into(),
        seconds: "5".into(),
        into_calls: true,
        into_windows: false,
        stays: false,
        start_if: String::new(),
        until_if: String::new(),
        until: String::new(),
    };
    ask(&engine, Request::Trace(TraceDo::Start { wish }));
    let view = |open| {
        let rows = Rows { from: 0, count: 200 };
        reply!(TraceRows, &engine, Request::TraceRows { rows, open, turned: Vec::new() })
    };
    let closed = until("the trace", || Some(view(false)).filter(|v| v.id.is_some() && !v.running));
    let open = view(true);
    assert!(open.count > closed.count, "{open:?}");
    let call = closed.rows.iter().find(|r| r.call).unwrap();
    assert!(!call.open);
    assert!(open.rows.iter().any(|r| r.used.is_some()));
    let registers = reply!(TraceRegisters, &engine, Request::TraceRegisters { line: 0 });
    assert_eq!(registers.general.last().unwrap().hex, format!("{:016X}", testbed.address("outer")));
    let text = format!("{:X}", call.address.0);
    assert!(reply!(FindInTrace, &engine, Request::FindInTrace { text }).contains(&call.line));
    testbed.is_well();
}

#[test]
#[ignore = "needs the testbed"]
fn speed_keys_choices_and_settings() {
    let mut testbed = Testbed::start();
    let engine = attach(&testbed);
    ask(&engine, Request::SetSpeed { speed: 2.0 });
    assert_eq!(status(&engine).speed.speed, 2.0);
    ask(&engine, Request::SetSpeed { speed: 1.0 });
    testbed.is_well();

    let address = format!("{:X}", testbed.address("gold"));
    ask(&engine, Request::AddAddress { address, kind: ValueType::Int });
    let id = status(&engine).entries[0].id;
    let keys = reply!(Hotkeys, &engine, Request::Hotkeys { id });
    let action = keys.actions.iter().find(|a| a.value).unwrap().id.clone();
    let f9 = keys.keys.iter().find(|k| k.name == "F9").unwrap().key;
    let row = HotkeyRow { from: None, action, keys: vec![f9], names: String::new(), value: "5".into() };
    ask(&engine, Request::EditEntry { id, edit: Edit::Hotkeys(vec![row]) });
    assert_eq!(status(&engine).entries[0].hotkeys, ["F9"]);

    ask(&engine, Request::Option(OptionDo::Ai { on: true, level: AiLevel::Table }));
    let options = reply!(Options, &engine, Request::Options);
    assert!(options.ai.open && options.ai.command.is_some());
    ask(&engine, Request::Option(OptionDo::Ai { on: false, level: AiLevel::Look }));
    assert!(!reply!(Options, &engine, Request::Options).ai.open);

    let Reply::Modules(modules) = ask(&engine, Request::Modules) else { panic!() };
    ask(&engine, Request::CompareCode { module: modules[0].base });
    let changed =
        until("comparing", || Some(reply!(ChangedCode, &engine, Request::ChangedCode)).filter(|c| !c.running));
    assert_eq!(changed.problem, None);
}

#[test]
#[ignore = "needs the testbed"]
fn unsaved_changes_are_offered_after_a_crash() {
    let folder = std::env::temp_dir().join(format!("scry-recovery-{}", std::process::id()));
    let engine = scry_engine::Engine::start_in(Some(folder.clone()));
    script(&engine, "Kept", "[ENABLE]\n[DISABLE]\n");
    until("the copy", || {
        let files = std::fs::read_dir(folder.join("recovery")).ok()?;
        files.flatten().any(|f| f.path().extension().is_some_and(|e| e == "json")).then_some(())
    });
    // Nobody was asked: as when the app has crashed.
    engine.close(false);
    drop(engine);
    std::thread::sleep(Duration::from_millis(1500));
    let engine = scry_engine::Engine::start_in(Some(folder.clone()));
    let found = status(&engine).recovery.expect("something to restore");
    ask(&engine, Request::Recover { name: found.name, restore: true });
    assert_eq!(status(&engine).groups[0].description, "Kept");
    engine.close(true);
    drop(engine);
    std::thread::sleep(Duration::from_millis(1500));
    let engine = scry_engine::Engine::start_in(Some(folder.clone()));
    assert!(status(&engine).recovery.is_none());
    drop(engine);
    std::fs::remove_dir_all(&folder).ok();
}
