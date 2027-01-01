//! Lua in cheats that looks at the table's entries, changes them, and turns them on and off.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, PartKind, Session};
use scry_table::{NodeId, Place, Table};
use std::time::{Duration, Instant};

const TABLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CheatTable CheatEngineTableVersion="45">
  <CheatEntries>
    <CheatEntry>
      <ID>7</ID>
      <Description>"Money"</Description>
      <VariableType>4 Bytes</VariableType>
      <Address>PLACE</Address>
      <Something ours="no">kept</Something>
    </CheatEntry>
    <CheatEntry>
      <ID>20</ID>
      <Description>"Player"</Description>
      <Options moHideChildren="1"/>
      <Color>0000FF</Color>
      <GroupHeader>1</GroupHeader>
      <CheatEntries>
        <CheatEntry>
          <ID>21</ID>
          <Description>"Weapon"</Description>
          <DropDownList DescriptionOnly="1">1:Sword
2:Bow
</DropDownList>
          <VariableType>2 Bytes</VariableType>
          <Address>PLACE+4</Address>
        </CheatEntry>
        <CheatEntry>
          <ID>22</ID>
          <Description>"Speed"</Description>
          <VariableType>Float</VariableType>
          <Address>PLACE+8</Address>
        </CheatEntry>
        <CheatEntry>
          <ID>23</ID>
          <Description>"Lost"</Description>
          <VariableType>Byte</VariableType>
          <Address>nowhere</Address>
        </CheatEntry>
      </CheatEntries>
    </CheatEntry>
  </CheatEntries>
SCRIPT</CheatTable>
"#;

struct Game {
    s: Session,
    process: Process,
    at: u64,
}

fn start(table_script: &str) -> Game {
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(256, None).unwrap();
    process.write(at, &[100, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0x40, 0x40]).unwrap();
    let script = table_script.replace('&', "&amp;").replace('<', "&lt;");
    let script = if script.is_empty() { script } else { format!("  <LuaScript>{script}</LuaScript>\n") };
    let xml = TABLE.replace("PLACE", &format!("{at:X}")).replace("SCRIPT", &script);
    let path = file("open");
    std::fs::write(&path, xml).unwrap();
    let mut s = Session::default();
    s.apply(Action::OpenTable(path.clone())).unwrap();
    std::fs::remove_file(path).unwrap();
    if !script.is_empty() {
        allow(&mut s);
    }
    assert!(s.messages.iter().all(|m| !m.is_error), "{:?}", s.messages);
    s.apply(Action::Attach(std::process::id())).unwrap();
    s.consent.rule = LuaRule::Always;
    Game { s, process, at }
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

fn file(name: &str) -> std::path::PathBuf {
    let id = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    std::env::temp_dir().join(format!("scry-records-{name}-{}-{id}.CT", std::process::id()))
}

fn lua(on: &str, off: &str) -> String {
    format!("[ENABLE]\n{{$lua}}\n{on}\n[DISABLE]\n{{$lua}}\n{off}\n")
}

impl Game {
    fn add(&mut self, name: &str, text: &str) -> NodeId {
        let (description, place) = (name.to_string(), Place::Inside(None));
        self.s.apply(Action::AddWrittenScript { description, text: text.into(), place }).unwrap();
        self.find(name).unwrap()
    }

    fn find(&self, name: &str) -> Option<NodeId> {
        self.s.table.all_entries().into_iter().rfind(|e| self.s.table.description(*e) == name)
    }

    /// Up to a question or the end.
    fn wait(&mut self) -> Result<(), String> {
        let start = Instant::now();
        while self.s.is_turning() && self.s.question().is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
            std::thread::sleep(Duration::from_millis(1));
            self.s.poll();
        }
        self.s.poll();
        self.s.turn_error.clone().map_or(Ok(()), Err)
    }

    fn turn(&mut self, entry: NodeId, on: bool) -> Result<(), String> {
        self.s.turn_error = None;
        self.s.apply(Action::Freeze { entry, on })?;
        self.wait()
    }

    fn answer(&mut self, yes: bool) -> Result<(), String> {
        let id = self.s.question().expect("a question").id;
        self.s.apply(Action::AnswerLua { id, yes })?;
        self.wait()
    }

    /// Turns on a script with this Lua, which has to work.
    fn run(&mut self, code: &str) -> NodeId {
        let entry = self.add("Test", &lua(code, ""));
        self.turn(entry, true).unwrap_or_else(|e| panic!("{e}"));
        assert!(self.s.is_active(entry), "{:?}", self.s.messages.last());
        entry
    }

    fn fails(&mut self, code: &str) -> String {
        let entry = self.add("Test", &lua(code, ""));
        let error = self.turn(entry, true).expect_err(code);
        assert!(!self.s.is_active(entry));
        self.s.apply(Action::RemoveEntries(vec![entry])).unwrap();
        error
    }

    fn check(&mut self, text: &str, entry: Option<NodeId>) -> Result<String, String> {
        self.s.apply(Action::CheckScript { text: text.into(), entry }).unwrap();
        while self.s.check.as_ref().unwrap().result.is_none() {
            std::thread::sleep(Duration::from_millis(1));
            self.s.poll();
        }
        self.s.check.take().unwrap().result.unwrap().map_err(|e| e.to_string())
    }

    fn bytes(&self, from: u64, len: usize) -> Vec<u8> {
        self.process.read_vec(self.at + from, len).unwrap()
    }
}

#[test]
fn entries_are_found_and_read() {
    let mut g =
        start("function name_of(entry) return entry.Description end\nassert(getAddressList()[0].Value == '??')");
    // What only reads is not asked about.
    g.s.consent.rule = LuaRule::Never;
    let at = g.at;
    let code = format!(
        "local list = getAddressList()
         assert(list.Count == 6 and list.getCount() == 6 and AddressList == list)
         assert(type(memrec) == 'userdata' and memrec.description == 'Test' and memrec.Index == 5 and not memrec.Active)
         assert(name_of(memrec) == 'Test' and memrec == list[5] and memrec ~= list[0])
         local money = list.getMemoryRecordByID(7)
         assert(money.ID == 7 and money.id == 7 and money.Value == '100' and money.value + 1 == 101)
         assert(money.Address == '{at:X}' and money.CurrentAddress == 0x{at:X} and money.getCurrentAddress() == 0x{at:X})
         assert(money.Type == vtDword and money.Parent == nil and money.Script == nil and money.OnNothing == nil)
         assert(money == list.getMemoryRecordByDescription('MONEY') and money == list['money'] and money == list:getMemoryRecordByID(7))
         assert(list.getMemoryRecordByID(999) == nil and list.getMemoryRecordByDescription('x') == nil)
         assert(list[-1] == nil and list[6] == nil and list.getMemoryRecord(0) == money and list.MemoryRecord[0] == money)
         local player = list.GetMemoryRecordByDescription('Player')
         assert(player.Count == 3 and player.IsGroupHeader and player.Value == '' and player.color == 0xff)
         assert(player.Options == '[moHideChildren]' and player[3] == nil)
         local weapon, speed, lost = player.Child[0], player[1], player.getChild(2)
         assert(weapon.Parent == player and weapon.Index == 2 and weapon.Value == '2')
         assert(weapon.DropDownCount == 2 and weapon.DropDownValue[1] == '2' and weapon.DropDownDescription[1] == 'Bow')
         assert(weapon.DropDownList.Text:find('Sword') and weapon.DropDownDescriptionOnly and not weapon.DropDownReadOnly)
         assert(tonumber(speed.Value) == 3 and speed.Type == vtSingle)
         assert(lost.Value == '??' and lost.getCurrentAddress() == 0)
         assert(tostring(memrec.Script):find('assert') and memrec.Type == vtAutoAssembler)"
    );
    let entry = g.run(&code);
    g.turn(entry, false).unwrap();
    let text = g.s.table.value(entry, "AssemblerScript").unwrap();
    g.check(&text, Some(entry)).unwrap();
}

#[test]
fn values_and_entries_change_in_one_step() {
    let mut g = start("");
    let at = g.at;
    let before = g.s.table.to_xml();
    let code = format!(
        "local list = getAddressList()
         list[0].Value = 5
         assert(list[0].Value == '5')
         local weapon = list.getMemoryRecordByID(21)
         weapon.Value = 10 / 5 - 1
         list.getMemoryRecordByID(22).setValue('1.5')
         list.getMemoryRecordByID(23).Address = string.format('%x', 0x{at:X} + 12)
         assert(list.getMemoryRecordByID(23).Value == '0')
         weapon.DropDownList.Text = '3:Axe\\n4:Staff'
         assert(weapon.DropDownCount == 2 and weapon.DropDownDescription[0] == 'Axe')
         memrec.color = 0x008000
         local new = list.createMemoryRecord()
         assert(new.Type == vtDword and new.ID == 25 and list.Count == 7)
         new.Description = 'New one'
         new.appendToEntry(list.getMemoryRecordByID(20))
         new.Type = vtBinary
         new.Binary.Startbit = 3
         new.setAddress(0x{at:X}, {{ 0x10, 0x20 }})
         assert(new.Parent.Description == 'Player' and list['new one'] == new and new.Type == vtBinary)
         local cheat = list.createMemoryRecord()
         cheat.Type = vtAutoAssembler
         cheat.Script = '[ENABLE]\\n[DISABLE]\\n'
         cheat.Description = 'Written'
         new = list.createMemoryRecord()
         new.IsGroupHeader = true
         new.Options = '[moHideChildren]'
         new.Description = 'Empty'
         list.getMemoryRecordByID(20)[0].delete()
         assert(not pcall(function() return weapon.Value end))"
    );
    let entry = g.run(&code);
    assert_eq!((g.bytes(0, 4), g.bytes(4, 2), g.bytes(8, 4)), (vec![5, 0, 0, 0], vec![1, 0], vec![0, 0, 0xc0, 0x3f]));
    let t = &g.s.table;
    let new = g.find("New one").unwrap();
    assert_eq!(t.parent_entry(new), g.find("Player"));
    assert_eq!((t.value(new, "BitStart").as_deref(), t.offsets(new)), (Some("3"), vec!["10".into(), "20".into()]));
    assert_eq!(g.find("Weapon"), None);
    assert_eq!(t.color(entry), Some([0, 0x80, 0]));
    assert!(t.flag(g.find("Empty").unwrap(), "GroupHeader"));

    // What is saved opens again, with all that nobody touched as it was.
    let path = file("saved");
    g.s.apply(Action::SaveTable { path: path.clone(), overwrite: true }).unwrap();
    let saved = Table::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.to_xml(), g.s.table.to_xml());
    assert!(saved.to_xml().contains(r#"<Something ours="no">kept</Something>"#));
    let written = saved.all_entries().into_iter().find(|e| saved.description(*e) == "Written").unwrap();
    assert_eq!(saved.value(written, "AssemblerScript").as_deref(), Some("[ENABLE]\n[DISABLE]\n"));

    // All of it is one step, the script itself another.
    g.turn(entry, false).unwrap();
    g.s.apply(Action::Undo).unwrap();
    assert_eq!(g.find("Test"), Some(entry));
    assert!(g.find("Weapon").is_some() && g.find("New one").is_none());
    g.s.apply(Action::Undo).unwrap();
    assert_eq!(g.s.table.to_xml(), before);
}

#[test]
fn others_go_on_and_off_at_once() {
    let mut g = start("");
    let at = g.at;
    let other = format!("[ENABLE]\nlabel(made)\nregistersymbol(made)\n{at:X}+20:\nmade:\n  db 1\n");
    let other = g.add("Other", &format!("{other}[DISABLE]\n{at:X}+20:\n  db 0\nunregistersymbol(made)\n"));
    let entry = g.add(
        "First",
        &format!(
            "[ENABLE]\n{{$lua}}
             local other = getAddressList().getMemoryRecordByDescription('Other')
             registerSymbol('mine', 0x{at:X})
             other.Active = true
             assert(other.Active and readByte(0x{at:X} + 0x20) == 1 and getAddress('made') == 0x{at:X} + 0x20)
             getAddressList()[0].Active = true
             assert(getAddressList()[0].Active)
             getAddressList()[0].Value = 77
             {{$asm}}\nmade+1:\n  db 9\n[DISABLE]\n{{$lua}}
             local other = getAddressList().getMemoryRecordByDescription('Other')
             if other.active then other.active = false end
             assert(not other.Active and readByte(0x{at:X} + 0x20) == 0)
             memoryrecord_unfreeze(getAddressList()[0])\n"
        ),
    );
    g.turn(entry, true).unwrap();
    let money = g.find("Money").unwrap();
    assert!(g.s.is_active(entry) && g.s.is_active(other) && g.s.is_active(money), "{:?}", g.s.messages);
    assert_eq!(g.bytes(0x20, 2), [1, 9]);
    // It is held at the value it got after that.
    g.process.write(at, &[0]).unwrap();
    g.s.tick();
    assert_eq!(g.bytes(0, 1), [77]);
    g.turn(entry, false).unwrap();
    assert!(!g.s.is_active(entry) && !g.s.is_active(other) && !g.s.is_active(money));
    assert_eq!(g.bytes(0x20, 1), [0]);
}

#[test]
fn scripts_that_turn_each_other_come_to_an_end() {
    let mut g = start("");
    // Itself, its parent, and round in a circle.
    let a = g.add(
        "A",
        &lua("memrec.Active = true\ngetAddressList()['B'].Active = true", "getAddressList()['B'].Active = false"),
    );
    let b = g.add(
        "B",
        &lua(
            "getAddressList()['A'].Active = true\nassert(not getAddressList()['A'].Active)",
            "getAddressList()['A'].Active = false",
        ),
    );
    g.turn(a, true).unwrap();
    assert!(g.s.is_active(a) && g.s.is_active(b), "{:?}", g.s.messages);
    g.turn(b, false).unwrap();
    assert!(!g.s.is_active(a) && !g.s.is_active(b));

    let code = "local n = tonumber(memrec.Description:match('%d+'))
                local next = getAddressList()['Step ' .. n + 1]
                if next then next.Active = true end";
    let steps: Vec<_> = (0..20).map(|n| g.add(&format!("Step {n}"), &lua(code, ""))).collect();
    g.turn(steps[0], true).unwrap();
    assert!(g.s.is_active(steps[0]) && !g.s.is_active(steps[19]), "too deep");
    assert!(g.s.messages.iter().any(|m| m.is_error && m.text.contains("too many entries turn each other on")));

    // One that goes on and off for ever can be cancelled.
    let entry =
        g.add("Loop", &lua("local a = getAddressList()['A']\nfor i = 1, 1e9 do a.Active = not a.Active end", ""));
    g.s.apply(Action::Freeze { entry, on: true }).unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(1));
        g.s.poll();
    }
    g.s.apply(Action::CancelTurning(entry)).unwrap();
    assert!(!g.s.is_turning() && !g.s.is_active(entry));
    // Lua is free again.
    g.run("assert(true)");
}

#[test]
fn a_failure_puts_the_table_back() {
    let mut g = start("");
    let money = g.find("Money").unwrap();
    let other = g.add("Other", &lua("local x", "local x"));
    let before = g.s.table.to_xml();
    let code = "local list = getAddressList()
                list[0].Value = 1
                list[0].Description = 'Gone'
                registerSymbol('mine', 1)
                list[0].Active = true
                list.createMemoryRecord()
                list['Other'].Active = true
                list.createMemoryRecord()
                error('at the end')";
    let entry = g.add("Bad", &lua(code, ""));
    let with = g.s.table.to_xml();
    assert!(g.turn(entry, true).unwrap_err().contains("at the end"));
    assert_eq!(g.s.table.to_xml(), with);
    assert_eq!(g.bytes(0, 1), [100]);
    assert!(!g.s.is_active(money) && !g.s.is_active(entry) && g.s.eval("mine").is_err());
    assert!(g.s.is_active(other), "as tables expect, and the user can turn it off");
    g.s.apply(Action::Undo).unwrap();
    assert_eq!(g.s.table.to_xml(), before);

    // Also when the text after it cannot be done.
    let entry =
        g.add("Bad", "[ENABLE]\n{$lua}\nmemrec.Description = 'Other name'\n{$asm}\nnowhere:\n db 1\n[DISABLE]\n");
    g.turn(entry, true).unwrap_err();
    assert_eq!(g.s.table.description(entry), "Bad");
    // The other one that fails is no mistake here, as tables expect.
    let code = "local bad = getAddressList()['Bad']\nbad.Active = true\nassert(not bad.Active)";
    g.run(code);
    assert!(g.s.messages.iter().any(|m| m.is_error && m.text.contains("Bad: ")));
}

#[test]
fn what_is_on_is_turned_off_before_it_goes() {
    let mut g = start("");
    let at = g.at;
    let on = |byte| format!("[ENABLE]\n{at:X}+30:\n  db {byte}\n[DISABLE]\n{at:X}+30:\n  db 0\n");
    let other = g.add("Other", &on(1));
    g.turn(other, true).unwrap();
    assert_eq!(g.bytes(0x30, 1), [1]);
    let error = g.fails("getAddressList()['Other'].Type = vtDword");
    assert!(error.contains("on cannot be changed"), "{error}");
    let error = g.fails("getAddressList()['Other'].IsGroupHeader = true");
    assert!(error.contains("on cannot become"), "{error}");
    let error = g.fails("memrec.delete()");
    assert!(error.contains("while it is being turned"), "{error}");
    g.run("held = getAddressList()['Other']\nheld.delete()\nassert(not pcall(function() held.Active = true end))");
    assert!(g.find("Other").is_none() && !g.s.is_active(other));
    assert_eq!(g.bytes(0x30, 1), [0]);
    let error = g.fails("held.Active = true");
    assert!(error.contains("no longer in the table"), "{error}");

    let stuck = g.add("Stuck", "[ENABLE]\n{$lua}\nlocal x\n{$asm}\n[DISABLE]\nnowhere:\n  db 1\n");
    g.turn(stuck, true).unwrap();
    let error = g.fails("getAddressList()['Stuck'].delete()");
    assert!(error.contains("Stuck could not be turned off"), "{error}");
    assert!(g.s.is_active(stuck) && g.find("Stuck").is_some());

    // Undoing what made a script of an entry would leave nothing to turn it off with.
    g.run("local m = getAddressList()[0]\nm.Type = vtAutoAssembler\nm.Script = '[ENABLE]\\n{$lua}\\nlocal x\\n[DISABLE]\\n'\nm.Active = true");
    let money = g.find("Money").unwrap();
    assert!(g.s.is_active(money));
    assert!(g.s.would_lose(&Action::Undo).iter().any(|lost| lost.0 == money));
}

#[test]
fn nothing_changes_without_a_yes() {
    let mut g = start("function change(entry) entry.Active = true end");
    g.s.consent.rule = LuaRule::Ask;
    let at = g.at;
    let writes = g.add("Writes", &lua(&format!("writeByte(0x{at:X}, 3)"), ""));
    let entry = g.add("First", &lua("getAddressList()['Writes'].Active = true\nmemrec.Description = 'Yes'", ""));
    g.turn(entry, true).unwrap();
    let question = g.s.question().unwrap();
    assert_eq!((question.name.as_str(), &question.writes[..]), ("First", &[".Active", ".Description"][..]));
    g.answer(true).unwrap();
    // The other one's code was not in that question.
    let question = g.s.question().unwrap();
    assert_eq!((question.name.as_str(), &question.writes[..]), ("Writes", &["writeByte"][..]));
    assert!(question.parts.iter().any(|p| p.kind == PartKind::On && p.code.contains("writeByte")));
    assert_eq!(g.bytes(0, 1), [100]);
    // A no to that is not one to the first.
    g.answer(false).unwrap();
    assert!(!g.s.is_active(writes) && g.s.is_active(entry));
    assert_eq!((g.bytes(0, 1), g.s.table.description(entry)), (vec![100], "Yes".into()));
    g.turn(entry, false).unwrap();

    g.s.apply(Action::SetDescription { entry, text: "First".into() }).unwrap();
    g.turn(entry, true).unwrap();
    g.answer(true).unwrap();
    g.answer(true).unwrap();
    assert!(g.s.is_active(writes) && g.s.is_active(entry));
    assert_eq!(g.bytes(0, 1), [3]);

    // Where it cannot be seen beforehand it is stopped on its way, and the question shows the table's script.
    for code in ["change(getAddressList()[0])", "local a = getAddressList()[0]\na['Val' .. 'ue'] = 1"] {
        let entry = g.add("Hidden", &lua(code, ""));
        let before = g.s.table.to_xml();
        g.turn(entry, true).unwrap();
        assert!(g.s.question().is_some(), "{code}");
        assert_eq!((g.bytes(0, 1), g.s.table.to_xml()), (vec![3], before));
        g.answer(false).unwrap();
        assert!(!g.s.is_active(g.find("Money").unwrap()));
    }
    g.s.consent.rule = LuaRule::Never;
    let entry = g.add("Never", &lua("memrec.Color = 1", ""));
    assert!(g.turn(entry, true).unwrap_err().contains("by your settings"));
}

#[test]
fn a_check_changes_no_entry() {
    let mut g = start("");
    let other = g.add("Other", &lua("local x", "local x"));
    let text = lua(
        "local list = getAddressList()
         list['Other'].Active = true
         assert(list['Other'].Active)
         list[0].Value = 3
         assert(list[0].Value == '3')
         list['Other'].delete()
         list.createMemoryRecord().Description = memrec.Description .. '!'
         assert(list['Check!'])",
        "assert(getAddressList()['Other'])",
    );
    let entry = g.add("Check", &text);
    let before = (g.s.table.to_xml(), g.s.table.revision());
    g.check(&text, Some(entry)).unwrap();
    assert_eq!((g.s.table.to_xml(), g.s.table.revision()), before);
    assert!(!g.s.is_active(other) && g.bytes(0, 1) == [100]);
}

#[test]
fn what_is_missing_says_so() {
    let mut g = start("");
    for (code, wanted) in [
        ("memrec.OnActivate = function() end", "it needs OnActivate of table entries"),
        ("pcall(function() memrec.DontSave = true end)", "it needs DontSave of table entries"),
        ("local x = memrec.HotkeyCount", "it needs HotkeyCount of table entries"),
        ("memrec.disableWithoutExecute()", "it needs disableWithoutExecute"),
        ("local x = getAddressList().getSelectedRecord()", "it needs getSelectedRecord"),
        ("memrec.Nonsense = 1", "an entry has no Nonsense"),
        ("memrec.ID = 1", "ID of an entry cannot be changed"),
        ("getAddressList()[0].Value = 'much'", "'much'"),
        ("local p = getAddressList()['Player']\np.appendToEntry(p[0])", "cannot go inside itself"),
        ("getAddressList()[0].Type = 99", "99 is no type"),
    ] {
        let error = g.fails(code);
        assert!(error.contains(wanted), "{code}: {error}");
    }
    // The table's own script goes on without it.
    let g = start("local ok, problem = pcall(function() getAddressList()[0].DontSave = true end)\nprint(ok, problem)");
    let said = g.s.messages.iter().find(|m| m.text.contains("Table script")).unwrap();
    assert!(said.text.contains("false") && said.text.contains("needs DontSave"), "{}", said.text);
}

/// As the script of a real table does for each place it finds.
#[test]
fn a_table_script_may_say_an_address_again() {
    let mut g = start(
        "local list = getAddressList()\n\
         list[0].Address = list[0].Address\n\
         setHeader(4096, 'Moved')\n\
         print('same', getHeader(4096), getComment(4096) == '', getHeader(8192) == '')\n\
         print(pcall(function() list[0].Address = '1234' end))",
    );
    g.s.tick();
    let said: Vec<_> = g.s.messages.iter().map(|m| m.text.clone()).collect();
    assert!(said.iter().any(|m| m.contains("same") && m.contains("Moved") && !m.contains("false")), "{said:?}");
    assert!(said.iter().any(|m| m.starts_with("Table script: true")), "{said:?}");
    assert_eq!(g.s.table.value(g.s.table.all_entries()[0], "Address").as_deref(), Some("1234"));
}

/// Scripts say each error once by comparing it with the last one, as the original's errors are text.
#[test]
fn a_caught_error_is_the_same_text_each_time() {
    let mut g = start(
        "local _, first = pcall(getFunctionRange)\n\
         local _, second = pcall(getFunctionRange)\n\
         print(type(first), first == second)",
    );
    std::thread::sleep(Duration::from_millis(150));
    g.s.tick();
    let said = g.s.messages.iter().find(|m| m.text.contains("Table script")).unwrap();
    assert!(said.text.contains("string") && said.text.contains("true"), "{}", said.text);
}
