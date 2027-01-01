//! `{$lua}` blocks in scripts, on memory of this program.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, Session};
use scry_table::{NodeId, Place};
use std::time::{Duration, Instant};

const CODE: [u8; 8] = [0x48, 0x8d, 0x41, 0x01, 0x90, 0x90, 0xc3, 0xcc];

/// A session attached to this program, and some code of it to change.
fn start(table_script: &str) -> (Session, Process, u64) {
    let mut s = Session::default();
    if !table_script.is_empty() {
        let script = table_script.replace('&', "&amp;").replace('<', "&lt;");
        let id = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
        let path = std::env::temp_dir().join(format!("scry-blocks-{}-{id}.CT", std::process::id()));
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

fn turn(s: &mut Session, entry: NodeId, on: bool) -> Result<(), String> {
    s.turn_error = None;
    s.apply(Action::Freeze { entry, on })?;
    let start = Instant::now();
    while s.is_turning() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(2));
        s.poll();
    }
    s.turn_error.clone().map_or(Ok(()), Err)
}

fn check(s: &mut Session, text: &str) -> Result<String, String> {
    s.apply(Action::CheckScript { text: text.into(), entry: None }).unwrap();
    while s.check.as_ref().unwrap().result.is_none() {
        std::thread::sleep(Duration::from_millis(2));
        s.poll();
    }
    s.check.take().unwrap().result.unwrap().map_err(|e| e.to_string())
}

#[test]
fn what_a_block_returns_becomes_part_of_the_script() {
    let (mut s, process, at) = start("function place(a) return string.format('%X', a) end");
    let now = || process.read_vec(at, 8).unwrap();
    let text = format!(
        "{{$lua}}
         if syntaxcheck then seen = 'check' else seen = 'run' end
         [ENABLE]
         local old = readBytes(0x{at:X}, 4, true)
         assert(old[1] == 0x48)
         registerSymbol('blk_here', 0x{at:X})
         setComment(0x{at:X}, 'from Lua')
         return 'define(NEW,CC CC)\\nblk_here+4:\\n db NEW'
         {{$asm}}
         // {{ a comment
         {at:X}:
         @@:
          db 11
         {{$lua}}
         return place(0x{at:X} + 1) .. ':\\n db 22 // two'
         {{$asm}}
         [DISABLE]
         unregisterSymbol('blk_here')
         return place(0x{at:X}) .. ':\\n db 48 8D 41 01 90 90'"
    )
    // The comment above is closed on the same line in this one.
    .replace("// { a comment", "// { a comment }");
    let entry = add(&mut s, &text);

    let said = check(&mut s, &text).unwrap();
    assert!(said.starts_with("No mistakes found. On writes 4 bytes, off writes 6.") && said.contains("Lua"), "{said}");
    assert_eq!(now(), CODE, "a check changes nothing");
    assert!(s.eval("blk_here").is_err() && !s.comments().contains_key(&at), "and names nothing");

    turn(&mut s, entry, true).unwrap();
    assert_eq!(now(), [0x11, 0x22, 0x41, 0x01, 0xcc, 0xcc, 0xc3, 0xcc]);
    assert_eq!(s.eval("blk_here"), Ok(at));
    assert_eq!(s.comments()[&at].comment, "from Lua");
    turn(&mut s, entry, false).unwrap();
    assert_eq!(now(), CODE);
    assert!(s.eval("blk_here").is_err());
}

#[test]
fn a_block_that_cannot_run_changes_nothing() {
    let helpers = "function starts(a) executeCodeLocal(a, 1) end\nfunction bad() local x = nil; return x + 1 end";
    let (mut s, process, at) = start(helpers);
    let on = |lua: &str| format!("[ENABLE]\n{at:X}:\n db 11 22\n{{$lua}}\n{lua}\n[DISABLE]\n{at:X}:\n db 48 8D\n");
    let off = |lua: &str| format!("[ENABLE]\n{at:X}:\n db 11 22\n[DISABLE]\n{{$lua}}\n{lua}\n");
    for (text, wanted) in [
        (on("\nexecuteCodeLocal(1, 2)"), "line 6: it needs executeCodeLocal, which Scry does not have yet"),
        (on("local w = _G['execute' .. 'CodeLocal']\n\nw(1, 2)"), "line 7: it needs executeCodeLocal"),
        // Caught, but not by us.
        (on("pcall(starts, 1)\nregisterSymbol('blk_no', 1)"), "it needs executeCodeLocal"),
        (on("starts(1)"), "line 5: it needs executeCodeLocal"),
        (on("assemble([[ x ]])"), "it needs assemble"),
        (on("local p = createForm()"), "it needs createForm"),
        (on("createThread(print)"), "it needs createThread"),
        (on("saveTable('x.CT')"), "it needs saveTable"),
        (on("local o = io\no.open('x', 'w')"), "it needs io"),
        (on("os.execute('calc')"), "it needs os"),
        (on("_G['o' .. 's'].execute('calc')"), "it needs os.execute"),
        (on("return debug.getinfo(1)"), "it needs debug"),
        (on("package.loadlib('x', 'y')"), "it needs package"),
        (on("require 'x'"), "it needs require"),
        (on("load('x')()"), "it needs load"),
        (on("shellExecute('calc')"), "it needs shellExecute"),
        (on("nobodyKnowsThis()"), "line 5: it needs nobodyKnowsThis"),
        (on("return string.dump(print)"), "line 5: "),
        (on("setmetatable({}, { __gc = print })"), "line 5: __gc"),
        (on("local a = 1\nreturn a +"), "unexpected symbol near <eof>"),
        (on("\nerror('no such thing')"), "line 6: no such thing"),
        (on("\n\nbad()"), "line 7: in line 2 of the table's Lua script: attempt to perform arithmetic"),
        (on("return 'foo rax'"), "line 4: in \"foo rax\", which this Lua returned: 'foo'"),
        (on("return '[DISABLE]'"), "line 4: this Lua returned [DISABLE]"),
        (on("return '{$lua}'"), "line 4: this Lua returned {$lua}"),
        (on("return ('nop\\n'):rep(1 << 20)"), "too much text"),
        (on("local t = {}\nwhile true do t[#t + 1] = ('x'):rep(1 << 20) .. #t end"), "not enough memory"),
        // It could not be turned off again.
        (off("executeCodeLocal(1, 2)"), "line 6: it needs executeCodeLocal"),
        (off("local x ="), "unexpected symbol near <eof>"),
        (off("nobodyKnowsThis()"), "line 6: it needs nobodyKnowsThis"),
    ] {
        let entry = add(&mut s, &text);
        let error = turn(&mut s, entry, true).expect_err(&text);
        assert!(error.contains(wanted), "{text}\n{error}");
        assert!(!s.is_active(entry));
        assert_eq!(process.read_vec(at, 8).unwrap(), CODE, "{text}");
    }
    assert!(s.eval("blk_no").is_err());
    // Not even bytecode that somebody hides in a text.
    let error = check(&mut s, &on("\u{1b}Lua")).unwrap_err();
    assert!(error.starts_with("line 5"), "{error}");
}

#[test]
fn a_block_that_never_ends_is_stopped() {
    let (mut s, process, at) = start("function answer() return 42 end");
    let text = |lua: &str| format!("[ENABLE]\n{at:X}:\n db 11\n{{$lua}}\n{lua}\n[DISABLE]\n");
    let long = "local many = {}\nmany[1] = 1\n";
    for lua in [
        "while true do end".to_string(),
        "while true do pcall(function() while true do end end) end".into(),
        "local function f() while true do xpcall(f, f) end end\nf()".into(),
        "while true do coroutine.resume(coroutine.create(function() while true do end end)) end".into(),
        "coroutine.wrap(function() while true do end end)()".into(),
        // These never leave C in Lua's own version.
        "return (('a'):rep(60)):find(('a?'):rep(60) .. ('a'):rep(60))".into(),
        "return (('a'):rep(3000)):gsub(('.-'):rep(9) .. 'b', '')".into(),
        "table.move({}, 1, 1 << 60, 2)".into(),
        "table.insert(setmetatable({}, { __len = function() return 1 << 60 end }), 1, 1)".into(),
        "table.remove(setmetatable({}, { __len = function() return 1 << 60 end }), 1)".into(),
        format!("{long}for i = 1, 1 << 60 do many[1] = i end"),
    ] {
        let entry = add(&mut s, &text(&lua));
        let start = Instant::now();
        s.apply(Action::Freeze { entry, on: true }).unwrap();
        assert!(s.turning(entry).is_some());
        std::thread::sleep(Duration::from_millis(60));
        // The window goes on meanwhile.
        s.tick();
        assert!(s.is_turning() && start.elapsed() < Duration::from_secs(1), "{lua}");
        s.apply(Action::CancelTurning(entry)).unwrap();
        assert!(!s.is_turning());
        // Lua is back for the next one, with all that the table gave it.
        let next = add(&mut s, "[ENABLE]\n{$lua}\nassert(answer() == 42)\n[DISABLE]\n");
        turn(&mut s, next, true).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5), "{:?} {lua}", start.elapsed());
        assert_eq!(process.read_vec(at, 8).unwrap(), CODE);
    }
    // And by itself, if nobody does.
    let entry = add(&mut s, &text("\nwhile true do pcall(error) end"));
    let error = turn(&mut s, entry, true).unwrap_err();
    // Stopped while it is inside `pcall`, it only knows where the block starts.
    assert!(["line 4", "line 6"].iter().any(|line| error.contains(&format!("{line}: it took too long"))), "{error}");
    assert_eq!(process.read_vec(at, 8).unwrap(), CODE);
}

#[test]
fn text_patterns_work_as_in_lua() {
    let text = "[ENABLE]
        {$lua}
        local function is(wanted, ...)
          local all = table.pack(...)
          for i = 1, all.n do all[i] = tostring(all[i]) end
          local got = table.concat(all, '|')
          if got ~= wanted then error(got .. ' instead of ' .. wanted, 2) end
        end
        is('2|3', ('hello'):find('el'))
        is('nil', ('hello'):find('xyz'))
        is('1|0', (''):find(''))
        is('6|5', ('hello'):find('', 6))
        is('nil', ('hello'):find('', 7))
        is('4|4', ('hello'):find('l', -2))
        is('2|2', ('a.b'):find('.', 2, true))
        is('3|4|b|5', ('a b=c'):find('(%a)=()', 1))
        is('key|value', ('key = value'):match('^(%w+)%s*=%s*(%w+)$'))
        is('nil', (' key'):match('^%w'))
        is('(a(b)c)', ('x(a(b)c)y'):match('%b()'))
        is('THE|QUICK', ('THE (QUICK) fox'):match('%f[%a](%a+)%f[%A].-%f[%a](%a+)%f[%A]'))
        is('\"|x', ('say \"x\"'):match('([\"\\'])(.-)%1'))
        is(']-', ('a]-b'):match('[]-]+'))
        is('bc', ('abcd'):match('[^a%d][b-c]'))
        is('12', ('x12'):match('%d+'))
        is('hexxo|2', ('hello'):gsub('l', 'x'))
        is('hexlo|1', ('hello'):gsub('l', 'x', 1))
        is('-h-i-|3', ('hi'):gsub('', '-'))
        is('-b-c-|3', ('abac'):gsub('a*', '-'))
        is('world hello|1', ('hello world'):gsub('(%w+) (%w+)', '%2 %1'))
        is('[ab]%|1', ('ab'):gsub('%w+', '[%0]%%'))
        is('ab ab|1', ('ab'):gsub('%w+', '%1 %1'))
        is('xaa|1', ('aaa'):gsub('^a', 'x'))
        is('A-2|2', ('a-b'):gsub('%w', { a = 'A', b = 2 }))
        is('a-B|2', ('a-b'):gsub('%w', function(c) return c == 'b' and 'B' end))
        is('1 2|2', ('$a $b'):gsub('%$(%w)', { a = 1, b = 2 }))
        local all = {}
        for k, v in ('a=1, b=2'):gmatch('(%w+)=(%w+)') do all[#all + 1] = k .. v end
        is('a1|b2', table.unpack(all))
        all = {}
        for p in ('abc'):gmatch('()') do all[#all + 1] = p end
        is('1|2|3|4', table.unpack(all))
        all = {}
        for w in ('one  two'):gmatch('%a*') do all[#all + 1] = '<' .. w .. '>' end
        is('<one>|<>|<two>', table.unpack(all))
        for _, bad in ipairs { '%', '[a', '(a', 'a)', '%1', '%f', '%b(' } do
          assert(not pcall(string.match, 'a', bad), bad)
        end
        assert(not pcall(string.gsub, 'a', 'a', '%2'))
        assert(not pcall(string.gsub, 'a', 'a', '%x'))
        -- Lists too: those are ours as well.
        local t = { 1, 2, 3 }
        table.insert(t, 4)
        table.insert(t, 1, 0)
        is('0|1|2|3|4', table.unpack(t))
        is('0', table.remove(t, 1))
        is('4', table.remove(t))
        is('nil', table.remove({}))
        is('1|2|3', table.unpack(t))
        is('1,2,3', table.concat(t, ','))
        is('1|1|2|3', table.unpack(table.move(t, 1, 3, 2)))
        is('2|3', table.unpack(table.move({ 1, 2, 3 }, 2, 3, 1, {})))
        table.sort(t, function(a, b) return a > b end)
        is('3|2|1|1', table.unpack(t))
        is('a-a', ('a'):rep(2, '-'))
        [DISABLE]";
    let (mut s, ..) = start("");
    let entry = add(&mut s, text);
    turn(&mut s, entry, true).unwrap();
    // Lua's own functions agree.
    let lua = text.split_once("{$lua}").unwrap().1.split_once("[DISABLE]").unwrap().0;
    mlua::Lua::new().load(lua).exec().unwrap();
}

#[test]
fn luacall_runs_its_text_as_lua() {
    let (mut s, process, at) = start("");
    let text = format!(
        "[ENABLE]\nluacall(registerSymbol('lc_here', 0x{at:X}))\n{at:X}:\n db 11\n[DISABLE]\nluacall(unregisterSymbol('lc_here'))\n{at:X}:\n db 48\n"
    );
    let entry = add(&mut s, &text);
    turn(&mut s, entry, true).unwrap();
    assert_eq!(process.read_vec(at, 1).unwrap(), [0x11]);
    assert_eq!(s.eval("lc_here"), Ok(at));
    turn(&mut s, entry, false).unwrap();
    assert_eq!(process.read_vec(at, 1).unwrap(), [0x48]);
    assert!(s.eval("lc_here").is_err());
}
