//! Reads the names of a made-up game, whole and broken. That real versions of Mono are built like it can only be tried
//! on those: `--example metadata`.

#[path = "made_up/mono.rs"]
mod made_up;

use made_up::Game;
use scry_core::Memory;
use scry_core::metadata::{ClassKind, Fail, Holds, Metadata, Place, User, mono};
use scry_core::value::Number;

struct Bytes<'a>(&'a Game);

impl Memory for Bytes<'_> {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let Some(at) = address.checked_sub(self.0.base).map(|at| at as usize) else { return false };
        let there = at.checked_add(out.len()).and_then(|end| self.0.bytes.get(at..end));
        there.map(|b| out.copy_from_slice(b)).is_some()
    }
}

fn read(game: &Game) -> Result<Metadata, Fail> {
    mono::read(&Bytes(game), &game.modules, game.word, &Default::default())
}

const BASE: u64 = 0x1000_0000;

fn both(test: impl Fn(&Game, &Metadata)) {
    for is_64 in [true, false] {
        let game = Game::new(Some(BASE), is_64);
        test(&game, &read(&game).unwrap());
    }
}

#[test]
fn names_types_and_parents() {
    both(|_, found| {
        assert_eq!(found.assemblies, ["mscorlib", "Assembly-CSharp"]);
        assert_eq!(found.classes.len(), 63 + 11);
        let class = |name: &str| &found.classes[found.class("Assembly-CSharp", name, 0).unwrap()];
        assert_eq!(class("Game.Vec").kind, ClassKind::Struct);
        assert_eq!(class("Game.Player").fields[2].name, "Main", "as the code has it");
        assert_eq!(class("Game.Manager").parent.as_ref().unwrap().text, "Singleton<Manager>");
        assert_eq!(class("Game.Player.Stats").name, "Player.Stats", "a class inside another");
        let singleton = |generics| found.class("Assembly-CSharp", "Game.Singleton", generics);
        assert!(singleton(0).is_none() && found.classes[singleton(1).unwrap()].suffix() == "<>");
        let manager = found.class("Assembly-CSharp", "Game.Manager", 0).unwrap();
        let parents: Vec<String> = found.parents(manager).into_iter().map(|p| p.0).collect();
        assert_eq!(parents, ["Singleton<Manager>", "Object"]);
    });
}

#[test]
fn fields_are_where_the_game_has_them() {
    both(|game, found| {
        let look = |name: &str| found.look(&Bytes(game), found.class("Assembly-CSharp", name, 0).unwrap());
        let player = look("Game.Player");
        let names: Vec<_> = player.iter().map(|level| level.class.name.as_str()).collect();
        assert_eq!(names, ["Player", "Unit", "Object"]);
        assert_eq!(player[0].fields[0].place, Place::Offset(0x20));
        let unit: Vec<_> = player[1].fields.iter().map(|m| m.place).collect();
        assert!(matches!(unit[..], [Place::Offset(0x18), Place::Address(_), Place::Constant, Place::PerThread]));
        let manager = look("Game.Manager");
        assert_eq!(manager[1].fields[0].kind.text, "Manager", "what the generic one was given");
        let never = look("Game.Never");
        assert_eq!((never[0].handle, never[0].fields[0].place), (None, Place::Unknown));

        let class = found.class("Assembly-CSharp", "Game.Player", 0).unwrap();
        let plain: Vec<_> =
            found.plain_fields(&Bytes(game), class).into_iter().map(|f| (f.offset, f.name, f.holds)).collect();
        // The start of an object is not in a struct that is part of another.
        let first = 0x20 + 0x10 - 2 * game.word as i64;
        let part = |offset, name: &str, number| (offset, name.to_string(), Holds::Number(number));
        let wanted = [
            part(0x18, "hp", Number::Int),
            part(first, "position.x", Number::Float),
            part(first + 4, "position.y", Number::Float),
        ];
        assert_eq!(plain, wanted);
    });
}

#[test]
fn compiled_methods_are_found_by_their_address() {
    both(|game, found| {
        let compiled = found.compiled(&Bytes(game));
        let class = |name: &str| found.class("Assembly-CSharp", name, 0).unwrap();
        assert_eq!(compiled.len(), 2, "one without a number is of no file");
        assert_eq!(compiled.start(class("Game.Unit"), 0x0600_0005), Some(0x7_0000));
        let at = compiled.at(0x7_203f).unwrap();
        assert_eq!((at.class, at.token, at.start), (class("Game.Player"), 0x0600_0006, 0x7_2000));
        assert_eq!([compiled.at(0x7_2040), compiled.at(0x6_ffff)], [None, None]);
        assert!(!found.compiled_stamp(&Bytes(game)).is_empty());
    });
}

#[test]
fn static_fields_have_an_address() {
    both(|game, found| {
        let find = |name: &str| found.find(&Bytes(game), name);
        let at = |name: &str| find(name).unwrap().unwrap();
        let gold = at("Player.gold");
        assert_eq!([at("Game.Player.gold"), at("player.GOLD"), at("Game.Player:gold")], [gold; 3]);
        assert_eq!(at("Player.Main"), gold + 8);
        assert_eq!(at("Player.alive"), at("Game.Unit.alive"), "that of its parent");
        assert_eq!(at("Manager.count"), at("Manager.instance") + 8, "that of a generic parent");
        assert_eq!(at("Player.Stats.total"), at("Player+Stats.total"));
        assert_ne!(at("Gold.Value"), at("GOLD.Value"), "only the case differs");
        for (name, why) in [
            ("gold.value", "can be several: Game.GOLD (Assembly-CSharp), Game.Gold (Assembly-CSharp)"),
            ("Unit.alive", "can be several: Game.Unit (Assembly-CSharp), Other.Unit (Assembly-CSharp)"),
            ("Never.used", "until the game uses its class"),
            ("Player.mine", "for each thread"),
            ("Singleton.count", "for each type"),
        ] {
            let error = find(name).unwrap().unwrap_err();
            assert!(error.contains(why), "{name}: {error}");
        }
        for name in ["Player.hp", "Player.MAX", "Player.nothing", "Nobody.gold", "gold", ".", ""] {
            assert_eq!(find(name), None, "{name}");
        }
        let text = |class: &str, field: &str| {
            let class = found.class("Assembly-CSharp", class, 0).unwrap();
            let at = found.look(&Bytes(game), class)[0].fields.iter().find(|f| f.field.name == field).unwrap().place;
            let Place::Address(at) = at else { panic!("{field}") };
            found.address_text(&Bytes(game), class, field, at).unwrap()
        };
        assert_eq!(text("Game.Player", "gold"), "Player.gold");
        assert_eq!(text("Other.Unit", "alive"), "Other.Unit.alive", "without its namespace it could be another");
    });
}

#[test]
fn texts_lead_to_the_method_that_uses_them() {
    both(|_, found| {
        let hits = found.search_texts("enough GOLD");
        let [(class, User::Method(method), used)] = hits[..] else { panic!("{hits:?}") };
        let class = &found.classes[class];
        assert_eq!((class.name.as_str(), class.methods[method].name.as_str()), ("Player", "Update"));
        assert_eq!(class.methods[method].uses[used].name, "Not enough gold");
        assert!(found.search_texts("silver").is_empty() && found.search_texts(" ").is_empty());
    });
}

#[test]
fn search_finds_the_best_first() {
    both(|_, found| {
        let names = |text: &str, fields: bool| {
            let name = |(class, field): (usize, Option<usize>)| {
                let class = &found.classes[class];
                field.map_or(class.full_name(), |f| format!("{}.{}", class.full_name(), class.fields[f].name))
            };
            found.search(text, fields).into_iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(names("player", false), ["Game.Player", "Game.Player.Stats"]);
        assert_eq!(names("GOLD", true), ["Game.Player.gold"]);
        assert_eq!(names("unit.al", true), ["Game.Unit.alive", "Other.Unit.alive"]);
        assert_eq!(names("", false).len(), found.classes.len());
        assert_eq!(names("", false).last().unwrap(), "System.ValueType", "libraries come last");
    });
}

#[test]
fn says_when_it_is_not_there_yet_or_unknown() {
    let mut game = Game::new(Some(BASE), true);
    let global = BASE + 0x1800;
    let domain = game.bytes[0x1800..0x1808].to_vec();
    game.set(global, 0, 0);
    assert_eq!(read(&game).err(), Some(Fail::NotYet), "Mono has not begun");
    game.bytes[0x1800..0x1808].copy_from_slice(&domain);
    let found = read(&game).unwrap();
    assert!(!found.is_outdated(&Bytes(&game)));
    // A list that goes round in circles ends all the same.
    let list = game.modules[0].size;
    let domain = u64::from_le_bytes(domain.try_into().unwrap());
    let at = (domain - BASE) as usize + 21 * 8;
    let node = u64::from_le_bytes(game.bytes[at..at + 8].try_into().unwrap());
    assert!(node > BASE + list);
    game.set(node, 1, node);
    assert!(found.is_outdated(&Bytes(&game)), "another list of assemblies");
    assert!(read(&game).is_ok());
    // Another function than the one we know.
    game.bytes[0x1100] = 0xe8;
    let found = read(&game).unwrap();
    let all = found.find(&Bytes(&game), "System.Part1.first");
    assert_eq!(all, None);
    game.bytes[0x1000] = 0xe8;
    assert!(matches!(read(&game), Err(Fail::Unknown(_))));
}

#[test]
fn stops_when_told() {
    let game = Game::new(Some(BASE), true);
    let progress = scry_core::scan::Progress::default();
    progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let result = mono::read(&Bytes(&game), &game.modules, 8, &progress);
    assert_eq!(result.err(), Some(Fail::Cancelled));
}

/// The game may be anything, also one that wants to do harm: it must never crash or hang scry.
#[test]
fn broken_games_do_no_harm() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut understood = 0;
    for round in 0..600 {
        let mut game = Game::new(Some(BASE), round % 2 == 0);
        let whole = (round % 3 == 0).then(|| read(&game).unwrap());
        let end = game.bytes.iter().rposition(|b| *b != 0).unwrap();
        for _ in 0..1 + random() % 40 {
            let at = random() as usize % (end - 8);
            match random() % 4 {
                0 => game.bytes[at] = random() as u8,
                1 => game.bytes[at..at + 4].fill(0xff),
                // Leads somewhere else.
                2 => game.bytes[at & !7..][..4]
                    .copy_from_slice(&((BASE + random() % end as u64) as u32 & !3).to_le_bytes()),
                _ => game.bytes[at] ^= 1 << (random() % 8),
            }
        }
        // Either from the start, or only after it was read.
        let Some(found) = whole.or_else(|| read(&game).ok()) else { continue };
        understood += 1;
        for class in 0..found.classes.len() {
            found.look(&Bytes(&game), class);
            found.plain_fields(&Bytes(&game), class);
            found.parents(class);
        }
        for name in ["Player.gold", "Manager.count", "Never.used"] {
            _ = found.find(&Bytes(&game), name);
        }
        found.is_outdated(&Bytes(&game));
        found.search("a", true);
    }
    assert!(understood > 250, "{understood}: too few to say anything");
}
