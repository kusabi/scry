//! Names of the game's classes as addresses, and as types. The game is made up, in memory of this program.

#[path = "../../core/tests/made_up/mono.rs"]
mod made_up;

use made_up::Game;
use scry_core::metadata::mono;
use scry_core::process::Process;
use scry_session::{Action, ClassKey, Session};
use scry_table::Place;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn start() -> (Session, Game) {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    assert!(!s.metadata.is_there(), "this program is not made with Mono");
    let game = Game::new(None, true);
    let process = Process::open(std::process::id()).unwrap();
    let found = mono::read(&process, &game.modules, game.word, &Default::default()).unwrap();
    s.metadata.found = Some(Arc::new(found));
    (s, game)
}

#[test]
fn a_static_field_is_an_address() {
    let (mut s, _game) = start();
    let gold = s.eval("Player.gold").unwrap();
    assert_eq!(s.eval("Game.Player.gold+8").unwrap(), gold + 8);
    let process = Process::open(std::process::id()).unwrap();
    process.write(gold, &1234u32.to_le_bytes()).unwrap();
    let (address, description, var_type) = ("Player.gold".to_string(), "Gold".into(), "4 Bytes".into());
    s.apply(Action::AddAddress { address, description, var_type, place: Place::Inside(None) }).unwrap();
    s.tick();
    let entry = s.table.all_entries()[0];
    assert_eq!(s.address(entry), Ok(gold));
    assert!(s.eval("Never.used").unwrap_err().contains("until the game uses its class"));
    assert!(s.eval("Unit.alive").unwrap_err().contains("can be several"));
    s.apply(Action::Detach).unwrap();
    assert!(s.metadata.found.is_none(), "another game has other names");
}

#[test]
fn scripts_can_use_it() {
    let (mut s, _game) = start();
    let gold = s.eval("Player.gold").unwrap();
    let mut check = |text: &str| {
        s.apply(Action::CheckScript { text: format!("[ENABLE]\n{text}\n[DISABLE]\n"), entry: None }).unwrap();
        let start = Instant::now();
        while s.check.as_ref().unwrap().result.is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "it does not end");
            std::thread::sleep(Duration::from_millis(2));
            s.poll();
        }
        s.check.take().unwrap().result.unwrap().map_err(|e| e.to_string())
    };
    check("Player.gold:\n dd 5").unwrap();
    let error = check("Never.used:\n dd 5").unwrap_err();
    assert!(error.contains("until the game uses its class"), "{error}");
    // Not a label in the middle of something else.
    let error = check("Player.gold:\n dd 5\nNever.used:\n dd 5").unwrap_err();
    assert!(error.contains("until the game uses its class"), "{error}");
    check(&format!("{{$lua}}\nassert(getAddress('Player.gold') == 0x{gold:X})\n{{$asm}}")).unwrap();
}

#[test]
fn a_class_becomes_a_type_in_one_step() {
    let (mut s, _game) = start();
    let key = |name: &str| ClassKey { assembly: "Assembly-CSharp".into(), name: name.into(), generics: 0 };
    let before = s.table.to_xml();
    s.apply(Action::AddClass(key("Game.Player"))).unwrap();
    let after = s.table.to_xml();
    for part in [r#"Name="Player""#, r#"Description="hp""#, r#"Description="position.y""#] {
        assert!(after.contains(part), "{part} in {after}");
    }
    assert!(s.apply(Action::AddClass(key("Game.Player"))).unwrap_err().contains("already"));
    assert!(s.apply(Action::AddClass(key("Game.Never"))).unwrap_err().contains("may not use it yet"));
    assert_eq!(s.table.to_xml(), after);
    s.apply(Action::Undo).unwrap();
    assert_eq!(s.table.to_xml(), before);
}
