//! The original's Mono functions in Lua. The game is made up, in memory of this program: compiling there, which needs
//! Mono itself, is only tried as far as it must not happen.

#[path = "../../core/tests/made_up/mono.rs"]
mod made_up;

use made_up::Game;
use scry_core::metadata::mono;
use scry_core::process::Process;
use scry_session::{Action, LuaRule, Session};
use scry_table::{Place, TableText};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn start() -> (Session, Game) {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let game = Game::new(None, true);
    let process = Process::open(std::process::id()).unwrap();
    let found = mono::read(&process, &game.modules, game.word, &Default::default()).unwrap();
    s.metadata.found = Some(Arc::new(found));
    (s, game)
}

fn run(code: &str) -> Result<(), String> {
    let (mut s, _game) = start();
    let text = format!("[ENABLE]\n{{$lua}}\n{code}\n{{$asm}}\n[DISABLE]\n");
    s.apply(Action::CheckScript { text, entry: None }).unwrap();
    let start = Instant::now();
    while s.check.as_ref().unwrap().result.is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(2));
        s.poll();
    }
    s.check.take().unwrap().result.unwrap().map(|_| ()).map_err(|e| e.to_string())
}

#[test]
fn classes_methods_and_fields_are_found() {
    run(r#"
        assert(monopipe == nil and LaunchMonoDataCollector() == 1 and monopipe)
        local player = mono_findClass('Game', 'Player')
        assert(player and mono_findClass('game', 'PLAYER') == player and not mono_findClass('', 'Nobody'))
        assert(readQword(player) == nil, 'a handle is no address')
        assert(mono_class_getFullName(player) == 'Game.Player')
        assert(mono_class_getStaticFieldAddress(player))
        assert(mono_class_getVTable(mono_enumDomains()[1], player))
        local gold
        for _, f in ipairs(mono_class_enumFields(player)) do
          if f.name == 'gold' then gold = f end
        end
        assert(gold.isStatic and gold.staticAddress == getAddress('Player.gold'))
        assert(mono_class_getStaticFieldAddress(player) + gold.offset == gold.staticAddress)
        -- A generic parent has static fields of its own for each type.
        local singleton = mono_class_getParent(mono_findClass('Game', 'Manager'))
        assert(mono_class_getStaticFieldAddress(singleton))
        local names = {}
        for _, a in ipairs(mono_enumAssemblies()) do
          local image = mono_getImageFromAssembly(a)
          names[#names + 1] = mono_image_get_name(image)
          assert(#mono_image_enumClasses(image) > 0)
        end
        assert(table.concat(names, ' ') == 'mscorlib Assembly-CSharp')
        local count = 0
        for _, a in ipairs(mono_enumAssemblies()) do
          for _, c in ipairs(mono_image_enumClasses(a)) do
            for _, m in ipairs(mono_class_enumMethods(c.class)) do
              local types, args, returns = mono_method_getSignature(m.method)
              assert(types and args and returns)
              count = count + 1
              -- Only pretends in a check, and never for what is not a method.
              assert(mono_compile_method(m.method))
            end
          end
        end
        assert(count == 67 and mono_compile_method(12345) == 0 and mono_compile_method(player) == 0)
        local add = mono_class_findMethod(player, 'Add')
        local types, _, returns = mono_method_getSignature(add)
        assert(types == 'int,int&,string' and returns == 'void', types)
        -- That of its parent, which the game has compiled already.
        local hurt = mono_findMethod('Game', 'Player', 'Hurt')
        assert(mono_compile_method(hurt) == 0x70000)
        local update = mono_compile_method(mono_findMethod('Game', 'Player', 'Update'))
        local info = mono_getJitInfo(update + 8)
        assert(update == 0x72000 and info.code_start == update and info.code_size == 0x40)
    "#)
    .unwrap();
}

/// FFIX's table looks for its functions in Mono's own table of what is compiled, by where their methods are.
#[test]
fn a_method_is_where_mono_has_it() {
    run(r#"
        local update = mono_findMethod('Game', 'Player', 'Update')
        assert(readInteger(update + 4) == 0x06000006, 'its number in the file')
        assert(mono_getJitInfo(0x72000).method == update)
        for _, m in ipairs(mono_class_enumMethods(mono_findClass('Game', 'Player'))) do
          if m.name == 'Update' then assert(m.method == update) end
        end
        assert(mono_method_getSignature(update) == '' and mono_method_getSignature(update + 8) == nil)
        -- Mono has not needed those of this class yet.
        local wake = mono_findMethod('Game', 'Unit', 'Wake')
        assert(readQword(wake) == nil and mono_method_getSignature(wake) == '')
    "#)
    .unwrap();
}

/// What the script names goes before where the table says a function was in an earlier run.
#[test]
fn functions_are_where_the_script_names_them() {
    let (mut s, _game) = start();
    let old = "void Player::Update(Player* self)";
    for (address, header) in [(0x8C2C_8610, old), (0x8C2D_0000, "void Player::Add()"), (0x8C2E_0000, "int Kept()")] {
        let (comment, header) = (String::new(), header.to_string());
        s.apply(Action::SetComment { address, comment, header }).unwrap();
    }
    let script = format!(
        "setHeader(0x8C2C8610, '') setHeader(0x8C2D0000, '') setHeader(0x1001, 'void Player::Add()')\n\
         setHeader(0x72000, '{old}') setHeader(0x70000, 'void Unit::Hurt()') print('named')"
    );
    s.consent.rule = LuaRule::Always;
    s.apply(Action::SetTableText { part: TableText::LuaScript, text: script }).unwrap();
    let start = Instant::now();
    while !s.messages.iter().any(|m| m.text.contains("Table script")) {
        assert!(start.elapsed() < Duration::from_secs(30), "{:?}", s.messages.last().map(|m| &m.text));
        std::thread::sleep(Duration::from_millis(20));
        s.tick();
    }
    let now = |s: &mut Session| {
        let mut all: Vec<_> = s.named_functions().into_iter().map(|f| (f.header, f.address)).collect();
        all.sort();
        all
    };
    let expected = |name: &str| {
        vec![
            ("int Kept()".to_string(), Some(0x8C2E_0000)),
            ("void Player::Add()".into(), None),
            (name.into(), Some(0x72000)),
            ("void Unit::Hurt()".into(), Some(0x70000)),
        ]
    };
    assert_eq!(now(&mut s), expected(old));

    // A new name stays one function: what the table has of it goes along.
    let new = "void Player::UpdateAll()";
    s.apply(Action::SetComment { address: 0x72000, comment: String::new(), header: new.into() }).unwrap();
    assert_eq!(now(&mut s), expected(new));
    assert_eq!(s.table.comments().len(), 3);
}

/// The table's own Lua is no script of two parts, and has no way to be tried.
#[test]
fn the_lua_of_the_table_is_only_read() {
    let (mut s, _game) = start();
    let mut check = |text: &str| {
        s.apply(Action::CheckLua(text.into())).unwrap();
        s.check.take().unwrap().result.unwrap()
    };
    assert!(check("-- Finds things\nlocal a = [[\nx|y\n]]\nerror('it ran')").is_ok());
    let wrong = check("local a = 1\nlocal b = = 2").unwrap_err();
    assert_eq!(wrong.line, Some(2), "{wrong:?}");
}

/// Without the user's yes to the collector nothing is put into the game, whatever Lua was allowed.
#[test]
fn a_method_is_not_compiled_without_the_collector() {
    let (mut s, _game) = start();
    s.consent.rule = LuaRule::Always;
    let text = "[ENABLE]\n{$lua}\nmono_compile_method(mono_findMethod('Game', 'Player', 'Add'))\n{$asm}\n[DISABLE]\n";
    let add = Action::AddWrittenScript { description: "Add".into(), text: text.into(), place: Place::Inside(None) };
    s.apply(add).unwrap();
    let entry = s.table.all_entries()[0];
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    let start = Instant::now();
    while s.is_turning() {
        assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(2));
        s.poll();
    }
    let said = s.turn_error.clone().unwrap_or_default();
    assert!(said.contains("Intrusive Collector"), "{said}");
    assert!(!s.metadata.has_collector());
}

/// FFIX's table script gives entries the address they have.
#[test]
fn the_table_script_can_name_places() {
    let (mut s, _game) = start();
    let script = "local t = createTimer(nil, false)\n\
        t.Interval = 100\n\
        t.OnTimer = function()\n\
        t.Enabled = false\n\
        LaunchMonoDataCollector()\n\
        local c = mono_findClass('Game', 'Player')\n\
        for _, f in ipairs(mono_class_enumFields(c)) do\n\
          if f.name == 'gold' then registerSymbol('MY_gold', f.staticAddress, true) end\n\
        end\n\
        local e = getAddressList()[0]\n\
        e.Address = 'MY_gold'\n\
        print('named')\n\
        end\n\
        t.Enabled = true";
    let (address, description, var_type) = ("MY_gold".to_string(), "Gold".into(), "4 Bytes".into());
    s.apply(Action::AddAddress { address, description, var_type, place: Place::Inside(None) }).unwrap();
    s.consent.rule = LuaRule::Always;
    s.apply(Action::SetTableText { part: TableText::LuaScript, text: script.into() }).unwrap();
    let start = Instant::now();
    while !s.messages.iter().any(|m| m.text.contains("Table script")) {
        assert!(start.elapsed() < Duration::from_secs(30), "{:?}", s.messages.last().map(|m| &m.text));
        std::thread::sleep(Duration::from_millis(20));
        s.tick();
    }
    let entry = s.table.all_entries()[0];
    assert_eq!(s.address(entry), Ok(s.eval("Player.gold").unwrap()));
}
