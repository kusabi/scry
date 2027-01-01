//! The original's group options: what is inside is turned and set along with an entry, and nothing stays on unseen.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, Session};
use scry_table::{NodeId, Table};

const TABLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CheatTable CheatEngineTableVersion="45">
  <CheatEntries>
    <CheatEntry>
      <ID>0</ID>
      <Description>"All"</Description>
      <Options moActivateChildrenAsWell="1" moDeactivateChildrenAsWell="1" moRecursiveSetValue="1"/>
      <GroupHeader>1</GroupHeader>
      <CheatEntries>
        <CheatEntry>
          <ID>1</ID>
          <Description>"Gold"</Description>
          <VariableType>4 Bytes</VariableType>
          <Address>PLACE</Address>
        </CheatEntry>
        <CheatEntry>
          <ID>2</ID>
          <Description>"Lost"</Description>
          <VariableType>4 Bytes</VariableType>
          <Address>nowhere</Address>
        </CheatEntry>
        <CheatEntry>
          <ID>3</ID>
          <Description>"Script"</Description>
          <VariableType>Auto Assembler Script</VariableType>
          <AssemblerScript>[ENABLE]
PLACE+8:
db 09
[DISABLE]
PLACE+8:
db 03
</AssemblerScript>
        </CheatEntry>
      </CheatEntries>
    </CheatEntry>
  </CheatEntries>
</CheatTable>
"#;

/// The session, this program, the bytes, and the entries: group, value, lost value, script.
fn start() -> (Session, Process, u64, [NodeId; 4]) {
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(64, None).unwrap();
    process.write(at, &[1, 0, 0, 0, 2, 0, 0, 0, 3]).unwrap();
    let id = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let path = std::env::temp_dir().join(format!("scry-groups-{}-{id}.CT", std::process::id()));
    std::fs::write(&path, TABLE.replace("PLACE", &format!("{at:X}"))).unwrap();
    let mut s = Session::default();
    s.apply(Action::OpenTable(path.clone())).unwrap();
    std::fs::remove_file(path).unwrap();
    s.apply(Action::Attach(std::process::id())).unwrap();
    s.consent.rule = LuaRule::Always;
    let all = s.table.all_entries().try_into().unwrap();
    (s, process, at, all)
}

#[test]
fn what_is_inside_goes_on_and_off_with_it() {
    let (mut s, process, at, [group, gold, lost, script]) = start();
    s.apply(Action::Freeze { entry: group, on: true }).unwrap();
    // The one that cannot be read does not stop the script after it.
    assert!(s.is_active(group) && s.is_active(gold) && s.is_active(script) && !s.is_active(lost));
    assert_eq!(process.read_vec(at + 8, 1).unwrap(), [9]);
    // Closing and deleting know about the script that came on with the group.
    for action in [Action::LetGo, Action::Detach, Action::RemoveEntries(vec![group])] {
        let lose: Vec<NodeId> = s.would_lose(&action).into_iter().map(|l| l.0).collect();
        assert_eq!(lose, [script]);
    }
    s.apply(Action::Freeze { entry: group, on: false }).unwrap();
    assert!([group, gold, script].iter().all(|e| !s.is_active(*e)));
    assert_eq!(process.read_vec(at + 8, 1).unwrap(), [3]);
    assert!(s.would_lose(&Action::LetGo).is_empty());
}

#[test]
fn without_the_option_to_turn_off_they_stay_on_and_can_be_turned_off_alone() {
    let (mut s, process, at, [group, gold, _, script]) = start();
    s.apply(Action::SetOption { entry: group, name: "moDeactivateChildrenAsWell", on: false }).unwrap();
    s.apply(Action::Freeze { entry: group, on: true }).unwrap();
    s.apply(Action::Freeze { entry: group, on: false }).unwrap();
    assert!(!s.is_active(group) && s.is_active(gold) && s.is_active(script));
    s.apply(Action::Freeze { entry: script, on: false }).unwrap();
    assert_eq!(process.read_vec(at + 8, 1).unwrap(), [3]);
}

#[test]
fn the_value_of_a_group_goes_to_what_is_inside() {
    let (mut s, process, at, [group, gold, ..]) = start();
    s.apply(Action::Freeze { entry: gold, on: true }).unwrap();
    s.apply(Action::SetValue { entry: group, text: "77".into() }).unwrap();
    assert_eq!(process.read_vec(at, 4).unwrap(), [77, 0, 0, 0]);
    s.tick();
    assert_eq!(process.read_vec(at, 4).unwrap(), [77, 0, 0, 0]);
}

#[test]
fn lua_turns_a_group_with_what_is_inside() {
    let (mut s, process, at, [group, gold, _, script]) = start();
    let turn = |s: &mut Session, on: bool| {
        let text = format!("[ENABLE]\n{{$lua}}\ngetAddressList()[0].Active = {on}\n[DISABLE]\n");
        let (description, place) = ("Lua".to_string(), scry_table::Place::Inside(None));
        s.apply(Action::AddWrittenScript { description, text, place }).unwrap();
        let entry = *s.table.all_entries().last().unwrap();
        s.apply(Action::Freeze { entry, on: true }).unwrap();
        for _ in 0..1000 {
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(s.turn_error, None);
    };
    turn(&mut s, true);
    assert!(s.is_active(group) && s.is_active(gold) && s.is_active(script));
    turn(&mut s, false);
    assert!(!s.is_active(group) && !s.is_active(gold) && !s.is_active(script));
    assert_eq!(process.read_vec(at + 8, 1).unwrap(), [3]);
}

#[test]
fn options_are_stored_as_cheat_engine_does() {
    let (mut s, .., [group, gold, ..]) = start();
    s.apply(Action::SetOption { entry: gold, name: "moHideChildren", on: true }).unwrap();
    assert!(s.table.to_xml().contains(r#"<Options moHideChildren="1"/>"#));
    s.apply(Action::SetOption { entry: gold, name: "moHideChildren", on: false }).unwrap();
    for name in ["moActivateChildrenAsWell", "moDeactivateChildrenAsWell", "moRecursiveSetValue"] {
        assert!(s.table.option(group, name));
        s.apply(Action::SetOption { entry: group, name, on: false }).unwrap();
    }
    let xml = s.table.to_xml();
    assert!(!xml.contains("Options"), "{xml}");
    assert!(Table::parse(&xml).is_ok());
}
