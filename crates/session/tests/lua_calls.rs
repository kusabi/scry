//! The functions of the original that only calculate or tell, and what cheats need around them.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, Session};
use scry_table::{NodeId, Place};
use std::time::{Duration, Instant};

const BYTES: [u8; 8] = [0x5C, 0x12, 0x9E, 0x77, 0xD3, 0x08, 0xAB, 0x41];

struct Game {
    s: Session,
    process: Process,
    at: u64,
}

fn start() -> Game {
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(256, None).unwrap();
    process.write(at, &BYTES).unwrap();
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    s.consent.rule = LuaRule::Always;
    Game { s, process, at }
}

impl Game {
    fn add(&mut self, name: &str, text: &str) -> NodeId {
        let (description, place) = (name.to_string(), Place::Inside(None));
        self.s.apply(Action::AddWrittenScript { description, text: text.into(), place }).unwrap();
        self.s.table.all_entries().into_iter().rfind(|e| self.s.table.description(*e) == name).unwrap()
    }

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

    fn turn(&mut self, entry: NodeId) -> Result<(), String> {
        self.s.turn_error = None;
        self.s.apply(Action::Freeze { entry, on: true })?;
        self.wait()
    }

    fn run(&mut self, code: &str) {
        let entry = self.add("Test", &lua(code));
        self.turn(entry).unwrap_or_else(|e| panic!("{e}"));
        assert!(self.s.is_active(entry), "{:?}", self.s.messages.last());
    }

    fn fails(&mut self, code: &str) -> String {
        let entry = self.add("Failing", &lua(code));
        self.turn(entry).expect_err(code)
    }

    fn check(&mut self, text: &str) -> Result<String, String> {
        self.s.apply(Action::CheckScript { text: text.into(), entry: None }).unwrap();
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

fn lua(code: &str) -> String {
    format!("[ENABLE]\n{{$lua}}\n{code}\n[DISABLE]\n")
}

#[test]
fn numbers_bits_bytes_and_text_are_calculated() {
    let mut g = start();
    g.run(
        "assert(bAnd(12, 10) == 8 and bOr(12, 10) == 14 and bXor(12, 10) == 6 and bShl(1, 4) == 16)
         assert(bShr(16, 4) == 1 and bNot(0) == -1 and bAnd(7.9, 5) == 5)
         assert(signExtend(0xff, 7) == -1 and signExtend(0x7f, 7) == 127)
         local function same(a, b) assert(#a == #b) for i = 1, #a do assert(a[i] == b[i], i) end end
         same(wordToByteTable(0x1234), { 0x34, 0x12 })
         same(dwordToByteTable(-2), { 254, 255, 255, 255 })
         assert(#qwordToByteTable(1) == 8 and #floatToByteTable(1.5) == 4 and #doubleToByteTable(1.5) == 8)
         assert(byteTableToWord({ 0x34, 0x12 }) == 0x1234 and byteTableToWord({ 255, 255 }, true) == -1)
         assert(byteTableToDword({ 254, 255, 255, 255 }) == 0xfffffffe)
         assert(byteTableToDword({ 0, 254, 255, 255, 255 }, true, 2) == -2)
         assert(byteTableToQword(qwordToByteTable(-5)) == -5)
         assert(byteTableToFloat(floatToByteTable(1.5)) == 1.5 and byteTableToDouble(doubleToByteTable(-2.25)) == -2.25)
         assert(byteTableToDword({ 1 }) == nil)
         local wide = wideStringToByteTable('Hi')
         same(wide, { 72, 0, 105, 0 })
         assert(byteTableToWideString(wide) == 'Hi')
         assert(('hero'):startsWith('he') and ('hero'):endsWith('ro') and not ('hero'):endsWith('he'))
         local parts = ('a,b,,c'):split(',')
         assert(#parts == 4 and parts[3] == '' and parts[4] == 'c')",
    );
}

#[test]
fn the_program_its_modules_and_code_are_told_about() {
    let mut g = start();
    let at = g.at;
    // A `nop`, and five bytes of a `mov eax, 1`.
    g.process.write(at + 64, &[0x90, 0xB8, 1, 0, 0, 0]).unwrap();
    let own = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    g.run(&format!(
        "local all = enumModules()
         assert(#all > 3 and #enumModules(getOpenedProcessID()) == #all and #enumModules(4) == 0)
         assert(all[1].Name == '{own}' and all[1].Size == getModuleSize('{own}') and all[1].PathToFile ~= '')
         assert(getModuleSize('$process') == all[1].Size and getModuleSize('no.dll') == nil)
         assert(inModule(all[1].Address) and not inModule({at}) and not inSystemModule(all[1].Address))
         assert(getNameFromAddress(all[1].Address + 16) == '{own}+10')
         assert(getInstructionSize({at} + 64) == 1 and getInstructionSize({at} + 65) == 5)
         assert(getPointerSize() == 8 and cheatEngineIs64Bit() and getOperatingSystem() == 0)
         assert(type(getCEVersion()) == 'number' and getCPUCount() >= 1)
         assert(isKeyPressed(0) == false and type(isKeyPressed('A')) == 'boolean')
         local pad = getXBox360ControllerState()
         assert(pad == nil or type(pad.GAMEPAD_A) == 'boolean')
         for _, m in ipairs(all) do
           if m.Name:lower() == 'kernel32.dll' then
             local raw, parts = getFileVersion(m.PathToFile)
             assert(parts.major >= 6 and raw >> 48 == parts.major)
             found = true
           end
         end
         assert(found)
         -- Only files that the program has loaded.
         assert(getFileVersion('C:\\\\Windows\\\\System32\\\\notepad.exe') == nil)"
    ));
}

#[test]
fn bytes_are_found_with_any_way_of_writing_one_that_may_be_anything() {
    let mut g = start();
    let at = g.at;
    g.run(&format!(
        "local from, to = {at}, {at} + 256
         local scan = createMemScan()
         scan.setOnlyOneResult(true)
         scan.firstScan(soExactValue, vtByteArray, nil, '5C xx 9E x D3 ?? * 41', nil, from, to, '', fsmNotAligned, '1')
         scan.waitTillDone()
         assert(scan.getOnlyResult() == from)
         scan.destroy()
         local all = createMemScan()
         all:firstScan(soExactValue, vtByteArray, rtRounded, '9E 77', '', from, to, '', fsmNotAligned, '', true)
         all.waitTillDone()
         local list = createFoundList(all)
         list.initialize()
         assert(list.Count == 1 and tonumber(list.Address[0], 16) == from + 2, list.Count)"
    ));
    let other = g.fails("createMemScan().firstScan(soExactValue, vtDword, nil, '5', nil, 0, -1)");
    assert!(other.contains("createMemScan for other than bytes"), "{other}");
    // `$process` is the program itself, also in the text of a script and in Lua.
    g.run("assert(AOBScanModuleUnique('$process', 'xx xx xx xx'))");
    let found = g.check("[ENABLE]\naobscanmodule(Here,$process,xx xx xx xx)\n[DISABLE]\n");
    assert!(found.is_ok(), "{found:?}");
}

#[test]
fn a_script_can_require_what_it_has_put_there_and_nothing_else() {
    let mut g = start();
    g.run(
        "package.preload['tools.count'] = function() times = (times or 0) + 1; return { five = 5 } end
         assert(require('tools.count').five == 5 and require('tools.count').five == 5 and times == 1)",
    );
    for code in ["require('io')", "require('socket')", "package.loadlib('a', 'b')", "package.searchpath('a', 'b')"] {
        let error = g.fails(code);
        assert!(error.contains("which Scry does not have yet"), "{code}: {error}");
    }
}

#[test]
fn what_a_function_names_counts_only_once_it_is_called() {
    let mut g = start();
    let at = g.at;
    // A window that is only made when asked for does not stop the script.
    g.run("function show() createForm() end\nif false then show() end");
    let write = format!("writeByte({at}, 1)");
    let error = g.fails(&format!("function show() createForm() end\n{write}\nshow()"));
    assert!(error.contains("createForm"), "{error}");
    assert_eq!(g.bytes(0, 1), BYTES[..1], "what was written is put back");
    // Outside of a function, and anywhere in `[DISABLE]`, it is refused before anything runs.
    let error = g.fails(&format!("{write}\nif false then createForm() end"));
    assert!(error.contains("createForm"), "{error}");
    let off = format!("[ENABLE]\n{{$lua}}\n{write}\n[DISABLE]\n{{$lua}}\nfunction f() createForm() end\n");
    let entry = g.add("Off", &off);
    g.turn(entry).unwrap_err();
    assert_eq!(g.bytes(0, 1), BYTES[..1]);
}

#[test]
fn copied_memory_is_asked_about_and_put_back_when_the_script_fails() {
    let mut g = start();
    let at = g.at;
    let copy = format!("copyMemory({at}, 8, {at} + 32)");
    // Not before the user says so.
    g.s.consent.rule = LuaRule::Never;
    let error = g.fails(&copy);
    assert!(error.contains("by your settings"), "{error}");
    g.s.consent.rule = LuaRule::Ask;
    let entry = g.add("Asks", &lua(&copy));
    g.turn(entry).unwrap();
    assert_eq!(g.s.question().expect("a question").writes, ["copyMemory"]);
    assert_eq!(g.bytes(32, 8), [0; 8]);
    let id = g.s.question().unwrap().id;
    g.s.apply(Action::AnswerLua { id, yes: false }).unwrap();

    g.s.consent.rule = LuaRule::Always;
    assert!(g.check(&lua(&copy)).is_ok());
    assert_eq!(g.bytes(32, 8), [0; 8], "a check changes nothing");
    g.fails(&format!("{copy}\nerror('no')"));
    assert_eq!(g.bytes(32, 8), [0; 8]);
    for bad in [format!("copyMemory({at}, 8, {at} + 32, 1)"), format!("copyMemory({at}, 1 << 40, {at} + 32)")] {
        g.fails(&bad);
    }
    g.run(&format!(
        "assert(copyMemory({at}, 8, {at} + 32) == {at} + 32)
         local made = copyMemory({at}, 8)
         assert(made ~= 0 and readQword(made) == readQword({at}))
         assert(copyMemory(8, 8, {at}) == nil)"
    ));
    assert_eq!(g.bytes(32, 8), BYTES);
}

#[test]
fn a_function_of_another_script_names_the_one_to_turn_on() {
    let mut g = start();
    g.add("Main", "[ENABLE]\n{$lua}\nfunction unlock(id) end\nhelper = function() end\n[DISABLE]\n");
    for code in ["unlock(5)", "helper()"] {
        let error = g.fails(code);
        assert!(error.contains("Turn on \"Main\" first"), "{error}");
        let checked = g.check(&lua(code)).unwrap_err();
        assert!(checked.contains("Turn on \"Main\" first"), "{checked}");
    }
    let error = g.fails("nobody_makes_this()");
    assert!(error.contains("turn that one on first"), "{error}");
    let error = g.fails("createForm()");
    assert!(error.contains("createForm, which Scry does not have yet"), "{error}");
}

#[test]
fn processes_are_only_told_about_and_menus_do_nothing() {
    let mut g = start();
    let pid = std::process::id();
    let own = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_uppercase();
    g.run(&format!(
        "assert(openProcess('{own}') and openProcess({pid}))
         assert(not openProcess('explorer.exe') and not openProcess(4))
         assert(getOpenedProcessID() == {pid})
         assert(getProcessIDFromProcessName('{own}') == {pid})
         assert(math.type(getProcessIDFromProcessName('System')) == 'integer')
         assert(getProcessIDFromProcessName('no such program.exe') == nil)
         local parent = getMainForm().Edit3 or getMainForm().Menu.Items
         local item = createMenuItem(parent)
         item.Caption, item.OnClick = 'Compact', function() end
         parent.add(item)
         assert(parent.Count == 1 and parent[0].Caption == 'Compact')
         getMainForm().Panel4.Visible = false"
    ));
}
