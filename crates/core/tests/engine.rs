use scry_core::Memory;
use scry_core::address::{Context, describe};
use scry_core::code::{Disassembler, references};
use scry_core::process::{Module, Process, Region, list};
use scry_core::scan::*;
use scry_core::value::*;
use std::sync::Arc;

struct Buffer {
    base: u64,
    bytes: Vec<u8>,
    /// A page that cannot be read.
    hole: Option<u64>,
}

impl Memory for Buffer {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let end = address + out.len() as u64;
        if self.hole.is_some_and(|h| address < h + 0x1000 && end > h) {
            return false;
        }
        let Some(at) = address.checked_sub(self.base).map(|a| a as usize) else { return false };
        match self.bytes.get(at..at + out.len()) {
            Some(bytes) => {
                out.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

impl Buffer {
    fn new(len: usize) -> Self {
        Buffer { base: 0x10000, bytes: vec![0; len], hole: None }
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn region(&self) -> Vec<Region> {
        vec![Region { base: self.base, size: self.bytes.len() as u64, writable: true, executable: true, mapped: false }]
    }
    fn scan(&self, options: &Options, test: Test, previous: Option<&Results>) -> Results {
        scan_memory(self, &self.region(), options, &test, previous, &Progress::default()).unwrap()
    }
}

fn number(kind: Number) -> Options {
    let kind = Kind::Number { kind, big_endian: false };
    Options { kind, ..Default::default() }
}

fn exact(text: &str) -> Test {
    Test::Exact(text.into())
}

fn addresses(r: &Results) -> Vec<u64> {
    r.get(0, 100).into_iter().map(|h| h.0 - 0x10000).collect()
}

#[test]
fn exact_scans_match_a_slow_search() {
    // Longer than a chunk, with hits on and around the border.
    let mut m = Buffer::new((9 << 20) + 6);
    let mut seed = 1u32;
    for b in &mut m.bytes {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        *b = (seed >> 16) as u8 & 3;
    }
    let edge = 4 << 20;
    for at in [0, 5, edge - 3, edge + 8, m.bytes.len() - 4] {
        m.put(at, &77777i32.to_le_bytes());
    }
    for align in [1, 2, 4] {
        let r = m.scan(&Options { align, ..number(Number::Int) }, exact("77777"), None);
        let slow: Vec<u64> = (0..m.bytes.len() - 3)
            .step_by(align)
            .filter(|i| m.bytes[*i..i + 4] == 77777i32.to_le_bytes())
            .map(|i| i as u64)
            .collect();
        assert_eq!(addresses(&r), slow, "align {align}");
        assert_eq!(r.len(), slow.len());
    }
    let r = m.scan(&Options { kind: Kind::Bytes, align: 1, ..Default::default() }, exact("D1 2F 01 ?0"), None);
    assert_eq!(addresses(&r), [0, 5, edge as u64 - 3, edge as u64 + 8, m.bytes.len() as u64 - 4]);
}

#[test]
fn not_finds_what_the_test_leaves_out() {
    let not = |test: Test| Test::Not(Box::new(test));
    let mut m = Buffer::new(16);
    for (i, value) in [5i32, 7, 9, 7].into_iter().enumerate() {
        m.put(i * 4, &value.to_le_bytes());
    }
    let o = number(Number::Int);
    assert_eq!(addresses(&m.scan(&o, not(exact("7")), None)), [0, 8]);
    assert_eq!(addresses(&m.scan(&o, not(Test::Bigger("7".into())), None)), [0, 4, 12]);
    assert_eq!(addresses(&m.scan(&o, not(Test::Between("5".into(), "7".into())), None)), [8]);
    let first = m.scan(&o, Test::Unknown, None);
    m.put(0, &6i32.to_le_bytes());
    assert_eq!(addresses(&m.scan(&o, not(Test::Increased), Some(&first))), [4, 8, 12]);
    let sevens = m.scan(&o, exact("7"), None);
    m.put(4, &8i32.to_le_bytes());
    assert_eq!(addresses(&m.scan(&o, not(exact("7")), Some(&sevens))), [4]);

    // Text: only among what an earlier scan found.
    let mut m = Buffer::new(16);
    m.put(0, b"gold");
    m.put(8, b"gold");
    let o = Options { kind: Kind::Text { wide: false, match_case: true }, align: 1, ..Default::default() };
    let gold = m.scan(&o, exact("gold"), None);
    m.put(8, b"iron");
    assert_eq!(addresses(&m.scan(&o, not(exact("gold")), Some(&gold))), [8]);
    assert!(scan_memory(&m, &m.region(), &o, &not(exact("gold")), None, &Progress::default()).is_err());
}

#[test]
fn unknown_value_narrows_down() {
    let mut m = Buffer::new(5 << 20);
    m.put(0x100, &100i32.to_le_bytes());
    m.put(0x480000, &100i32.to_le_bytes());
    let o = number(Number::Int);
    let a = m.scan(&o, Test::Unknown, None);
    assert_eq!(a.len(), (5 << 20) / 4);
    assert_eq!(a.get(0x40, 1), [(0x10100, 100i32.to_le_bytes().to_vec())]);
    assert_eq!(a.value_at(0x10100), Some(100i32.to_le_bytes().to_vec()));
    assert_eq!((a.value_at(0x10101), a.value_at(0xffff)), (None, None));
    m.put(0x100, &90i32.to_le_bytes());
    m.put(0x480000, &110i32.to_le_bytes());
    assert_eq!(addresses(&m.scan(&o, Test::Changed, Some(&a))), [0x100, 0x480000]);
    assert_eq!(m.scan(&o, Test::Unchanged, Some(&a)).len(), a.len() - 2);
    assert_eq!(addresses(&m.scan(&o, Test::Increased, Some(&a))), [0x480000]);
    let b = m.scan(&o, Test::DecreasedBy("10".into()), Some(&a));
    assert_eq!(addresses(&b), [0x100]);
    m.put(0x100, &80i32.to_le_bytes());
    assert_eq!(addresses(&m.scan(&o, Test::Decreased, Some(&b))), [0x100]);
    assert_eq!(m.scan(&o, exact("90"), Some(&b)).len(), 0);
}

#[test]
fn compared_with_an_earlier_scan_and_by_percentage() {
    let mut m = Buffer::new(1 << 16);
    let o = number(Number::Int);
    let places = [0x100, 0x200, 0x300];
    let set = |m: &mut Buffer, values: [i32; 3]| {
        places.iter().zip(values).for_each(|(at, v)| m.put(*at, &v.to_le_bytes()));
    };
    set(&mut m, [100, 200, 50]);
    // Most places hit: bits and a file. Then three: offsets and values.
    let first = m.scan(&o, Test::Unknown, None);
    set(&mut m, [150, 220, 50]);
    let saved = m.scan(&o, Test::Unknown, Some(&first));
    set(&mut m, [110, 180, 55]);
    let against = |test: Test, previous: &Results, with: &Results| {
        addresses(&scan_memory_against(&m, &test, previous, with, &Progress::default()).unwrap())
    };
    let at = |i: usize| places[i] as u64;
    let up = |from: &str, to: &str| Test::IncreasedByPercent(from.into(), to.into());
    let down = |from: &str, to: &str| Test::DecreasedByPercent(from.into(), to.into());
    for previous in [&saved, &m.scan(&o, Test::Changed, Some(&saved))] {
        assert_eq!(against(Test::Increased, previous, &first), [at(0), at(2)]);
        assert_eq!(against(up("10", ""), previous, &first), [at(0), at(2)]);
        assert_eq!(against(down("10", ""), previous, &first), [at(1)]);
        assert_eq!(against(down("20", "30"), previous, &saved), [at(0)]);
        assert_eq!(against(Test::DecreasedBy("40".into()), previous, &saved), [at(0), at(1)]);
    }
    // Against the last one too, and with few hits to compare with.
    let few = m.scan(&o, Test::Changed, Some(&saved));
    assert_eq!(against(up("10", ""), &saved, &few), Vec::<u64>::new());
    assert_eq!(against(Test::Unchanged, &saved, &few), [at(0), at(1), at(2)]);
    assert_eq!(addresses(&m.scan(&o, up("10", ""), Some(&saved))), [at(2)]);
}

#[test]
fn results_can_be_taken_out() {
    let mut m = Buffer::new(5 << 20);
    for at in [0x100, 0x200, 0x480000] {
        m.put(at, &100i32.to_le_bytes());
    }
    let o = number(Number::Int);
    // Kept one by one, and as a map of the many.
    let few = m.scan(&o, exact("100"), None);
    let left = few.without(&[0x10200, 0x10201].into());
    assert_eq!(addresses(&left), [0x100, 0x480000]);
    assert_eq!((left.value_at(0x10200), left.value_at(0x10100)), (None, few.value_at(0x10100)));

    let many = m.scan(&o, Test::Unknown, None);
    let left = many.without(&[0x10000, 0x10001, 0x10100].into());
    assert_eq!(left.len(), many.len() - 2);
    assert_eq!(left.value_at(0x10100), None);
    assert_eq!(left.value_at(0x10200), Some(100i32.to_le_bytes().to_vec()));
    assert_eq!(addresses(&m.scan(&o, exact("100"), Some(&left))), [0x200, 0x480000]);
}

#[test]
fn memory_that_cannot_be_read_gives_no_hits() {
    let mut m = Buffer::new(0x5000);
    m.hole = Some(0x12000);
    let o = number(Number::Int);
    let a = m.scan(&o, exact("0"), None);
    assert_eq!(a.len(), 0x4000 / 4);
    assert!(!a.get(0, usize::MAX).iter().any(|h| (0x12000..0x13000).contains(&h.0)));
    m.hole = Some(0x11000);
    assert_eq!(m.scan(&o, Test::Unchanged, Some(&a)).len(), 0x3000 / 4);
}

#[test]
fn floats_are_found_by_what_the_game_shows() {
    let mut m = Buffer::new(0x100);
    for (at, v) in [(0, 1.5f32), (4, 1.46), (8, 1.54), (12, 1.56), (16, 2.2), (20, f32::NAN)] {
        m.put(at, &v.to_le_bytes());
    }
    let o = number(Number::Float);
    assert_eq!(addresses(&m.scan(&o, exact("1.5"), None)), [0, 4, 8]);
    assert_eq!(addresses(&m.scan(&o, exact("1.50"), None)), [0]);
    assert_eq!(addresses(&m.scan(&o, exact("2"), None)), [0, 8, 12, 16]);
    assert_eq!(addresses(&m.scan(&o, Test::Bigger("1.5".into()), None)), [8, 12, 16]);
}

#[test]
fn big_endian_and_text() {
    let mut m = Buffer::new(0x100);
    m.put(0x10, &1234i32.to_be_bytes());
    m.put(0x20, &2.5f32.to_be_bytes());
    m.put(0x31, b"Hello World");
    m.put(0x51, &"héLLo".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let be = |kind| Options { kind: Kind::Number { kind, big_endian: true }, ..Default::default() };
    assert_eq!(addresses(&m.scan(&be(Number::Int), exact("1234"), None)), [0x10]);
    assert_eq!(addresses(&m.scan(&be(Number::Float), exact("2.5"), None)), [0x20]);
    let text = |wide, match_case| Options { kind: Kind::Text { wide, match_case }, align: 1, ..Default::default() };
    assert_eq!(addresses(&m.scan(&text(false, false), exact("hello world"), None)), [0x31]);
    assert_eq!(m.scan(&text(false, true), exact("hello world"), None).len(), 0);
    assert_eq!(addresses(&m.scan(&text(true, false), exact("HéllO"), None)), [0x51]);
}

#[test]
fn values_show_and_parse() {
    let s = Style::default();
    let int = ValueType::number(Number::Int);
    assert_eq!(int.format(&[0xff; 4], s), "-1");
    assert_eq!(int.format(&[0xff; 4], Style { signed: false, hex: false }), "4294967295");
    assert_eq!(int.format(&[1, 2, 0, 0], Style { signed: true, hex: true }), "00000201");
    assert_eq!(int.format(&[1], s), "??");
    assert_eq!(int.parse("4294967295", s, &[]).unwrap(), [0xff; 4]);
    assert_eq!(int.parse("0x10", s, &[]).unwrap(), [0x10, 0, 0, 0]);
    assert!(int.parse("4294967296", s, &[]).is_err());
    assert!(ValueType::number(Number::Byte).parse("-129", s, &[]).is_err());
    let float = ValueType::number(Number::Float);
    assert_eq!(float.format(&0.1f32.to_le_bytes(), s), "0.1");
    assert_eq!(float.format(&1e30f32.to_le_bytes(), s), "1e30");
    let be = ValueType::Number { kind: Number::Int, big_endian: true };
    assert_eq!(be.format(&[0, 0, 4, 0xd2], s), "1234");
    assert_eq!(be.parse("1234", s, &[]).unwrap(), [0, 0, 4, 0xd2]);
    let bits = ValueType::Bits { start: 6, len: 3 };
    assert_eq!(bits.size(), 2);
    assert_eq!(bits.format(&[0b1100_0000, 0b0000_0000], s), "3");
    assert_eq!(bits.parse("5", s, &[0b1100_0001, 0b10]).unwrap(), [0b0100_0001, 0b11]);
    assert!(bits.parse("8", s, &[0, 0]).is_err());
    let text = ValueType::Text { len: 8, wide: false, stop_at_zero: true };
    assert_eq!(text.format(b"abc\0defg", s), "abc");
    assert_eq!(text.parse("abc", s, &[]).unwrap(), b"abc\0");
    assert!(ValueType::Bytes { len: 2 }.parse("90 ??", s, &[]).is_err());
}

#[test]
fn addresses_as_cheat_engine_writes_them() {
    let mut m = Buffer::new(0x100);
    m.put(0x10, &0x10020u64.to_le_bytes());
    m.put(0x28, &0x10040u64.to_le_bytes());
    let module = |name: &str, base| Module { name: name.into(), path: String::new(), base, size: 0x100 };
    let modules = [module("my game-2.exe", 0x10000), module("a.dll", 0x20000)];
    let symbol = |name: &str| (name == "party").then_some(0x10010);
    let c = Context { memory: &m, modules: &modules, pointer_size: 8, symbol: &symbol };
    for (text, want) in [
        ("1A", 0x1a),
        ("0x1A", 0x1a),
        ("\"my game-2.exe\"+10", 0x10010),
        ("My Game-2.exe+10", 0x10010),
        ("[party]+8", 0x10028),
        ("[[party]+8]+4", 0x10044),
        ("[ party + 0 ] - 10", 0x10010),
        ("a.dll+2*8", 0x20010),
        ("-8", u64::MAX - 7),
        ("(party+2)*2", 0x20024),
    ] {
        assert_eq!(c.eval(text), Ok(want), "{text}");
    }
    for bad in ["", "nothing", "[party", "1 2", "[5]", "1+", "\"a.dll"] {
        assert!(c.eval(bad).is_err(), "{bad}");
    }
    // The first offset in the file is added last.
    assert_eq!(c.follow(0x10010, &["4".into(), "8".into()]), Ok(0x10044));
    assert_eq!(describe(0x20010, &modules), "\"a.dll\"+10");
}

#[test]
fn code_is_read_both_ways() {
    // mov rax,[rip+10] / push rbx / sub rsp,20 / call +0 / cmp byte ptr [rip+x],5 / jne / ret
    let code = [
        0x48, 0x8b, 0x05, 0x10, 0, 0, 0, 0x53, 0x48, 0x83, 0xec, 0x20, 0xe8, 0, 0, 0, 0, 0x80, 0x3d, 0xff, 0, 0, 0, 5,
        0x75, 0xe6, 0xc3,
    ];
    let mut m = Buffer::new(0x200);
    m.bytes.fill(0xcc);
    m.put(0x40, &code);
    let base = 0x10040;
    let mut d = Disassembler::new(true, Arc::new(Vec::new()));
    let lines = d.lines(&m, base, 7);
    let starts: Vec<u64> = lines.iter().map(|l| l.address - base).collect();
    assert_eq!(starts, [0, 7, 8, 12, 17, 24, 26]);
    assert_eq!(lines[0].text(), "mov rax, [10057]");
    assert_eq!(lines[0].target, Some(base + 0x17));
    assert!(lines[6].ends_flow);
    for (n, line) in lines.iter().enumerate() {
        assert_eq!(d.back(&m, base + 26, 6 - n), line.address, "{n} from the end");
    }
    // In the middle of the first instruction: what is above it gives way, not the line itself.
    let above = d.back(&m, base + 1, 3);
    let through: Vec<u64> = d.lines_through(&m, above, base + 1, 9).iter().map(|l| l.address).collect();
    let own: Vec<u64> = d.lines(&m, base + 1, 9).iter().map(|l| l.address).collect();
    let at = through.iter().position(|a| *a == base + 1).expect("no line starts there");
    assert!(at >= 3 && through.len() == 9 && own.starts_with(&through[at..]), "{through:x?} {own:x?}");
    assert!(d.lines(&m, above, 9).iter().all(|l| l.address != base + 1), "nothing was in the way");
    let refs = |to| references(&m, &m.region(), true, to, &|| false);
    assert_eq!(refs(base + 0x17), [base]);
    assert_eq!(refs(base + 0x11), [base + 12]);
    assert_eq!(refs(base + 0x18 + 0xff), [base + 17]);
    assert_eq!(refs(base), [base + 24]);
}

#[test]
fn our_own_process() {
    let me = std::process::id();
    assert!(list().unwrap().iter().any(|p| p.pid == me));
    let p = Process::open(me).unwrap();
    assert!(p.is_alive() && p.is_64 == cfg!(target_pointer_width = "64"));
    let modules = p.modules().unwrap();
    assert_eq!(modules[0].name, p.name);
    static TEXT: &[u8] = b"scry writes to read-only memory";
    let at = TEXT.as_ptr() as u64;
    p.write(at, b"C").unwrap();
    assert_eq!(p.read_vec(at, 4).unwrap(), b"Ccry");
    assert!(p.write(0x10, b"C").is_err());
    let secret = Box::new(0x1357_2468_9abc_def0u64);
    let o = Options { align: 8, ..number(Number::Long) };
    let r = scan(&p, &o, &exact(&secret.to_string()), None, &Progress::default()).unwrap();
    let want = &raw const *secret as u64;
    assert!(r.get(0, 1000).iter().any(|h| h.0 == want));
}

#[test]
fn pointers_lead_from_the_module_to_the_target() {
    use scry_core::pointers::{Path, Settings, find, follow};
    for size in [8usize, 4] {
        let mut memory = Buffer::new(0x8000);
        let base = memory.base;
        let mut pointer = |at: usize, to: u64| memory.put(at, &to.to_le_bytes()[..size]);
        // Fixed 0x40 -> object 0x3000, its field 0x18 -> object 0x5000, whose field 0x24 is the target.
        pointer(0x40, base + 0x3000);
        pointer(0x3018, base + 0x5000);
        // Around in a circle, which must not go on for ever.
        pointer(0x5000, base + 0x3000);
        let module = Module { name: "game.exe".into(), path: String::new(), base, size: 0x1000 };
        let target = base + 0x5024;
        let found =
            find(&memory, &memory.region(), &[module], size, target, &Settings::default(), &Progress::default());
        let path = Path { base: base + 0x40, offsets: vec![0x18, 0x24] };
        assert_eq!(found.all, std::slice::from_ref(&path));
        assert_eq!(follow(&memory, size, &path), Some(target));
    }
}

#[test]
fn a_pointer_search_keeps_to_its_settings() {
    use scry_core::pointers::{Settings, Starts, find};
    for size in [8usize, 4] {
        let mut memory = Buffer::new(0x9000);
        let base = memory.base;
        let mut pointer = |at: usize, to: u64| memory.put(at, &to.to_le_bytes()[..size]);
        // The game leads to 0x4000, and so does Windows. From 0x4018 it goes to the target.
        pointer(0x40, base + 0x4000);
        pointer(0x1040, base + 0x4000);
        pointer(0x4018, base + 0x6000);
        // The library leads there at once. The game has a way to the library too.
        pointer(0x2040, base + 0x6000);
        pointer(0x80, base + 0x2000);
        // Farther away.
        pointer(0xc0, base + 0x5000);
        let module = |name: &str, path: &str, at: u64| Module {
            name: name.into(),
            path: format!(r"{path}\{name}"),
            base: base + at,
            size: 0x1000,
        };
        let modules = [
            module("game.exe", r"C:\Game", 0),
            module("user32.dll", r"C:\Windows\System32", 0x1000),
            module("engine.dll", r"C:\Game", 0x2000),
        ];
        // Each as where it starts and its offsets.
        let search = |settings: Settings| {
            let progress = Progress::default();
            let found = find(&memory, &memory.region(), &modules, size, base + 0x6024, &settings, &progress);
            let mut found: Vec<_> = found.all.into_iter().map(|p| (p.base - base, p.offsets)).collect();
            found.sort();
            found
        };
        let usual = Settings::default();
        let [game, windows] = [0x40, 0x1040].map(|at| (at, vec![0x18, 0x24]));
        let engine = (0x2040, vec![0x24]);
        assert_eq!(search(usual.clone()), [game.clone(), windows.clone(), engine.clone()]);
        assert_eq!(search(Settings { depth: 1, ..usual.clone() }), std::slice::from_ref(&engine));
        assert_eq!(search(Settings { reach: 0x23, ..usual.clone() }), []);
        let far = search(Settings { reach: 0x1024, ..usual.clone() });
        assert!(far.contains(&(0xc0, vec![0x1024])), "{far:x?}");

        assert_eq!(search(Settings { starts: Starts::NotWindows, ..usual.clone() }), [game.clone(), engine.clone()]);
        // Now that no way starts in the library, one through it counts.
        let through = (0x80, vec![0x40, 0x24]);
        let only = |name: &str| Settings { starts: Starts::Only(vec![name.into()]), ..usual.clone() };
        assert_eq!(search(only("Game.exe")), [game.clone(), through.clone()]);

        let ends = |ends: &[u64]| Settings { ends: ends.into(), ..usual.clone() };
        assert_eq!(search(ends(&[0x24])), [game.clone(), windows.clone(), engine]);
        assert_eq!(search(ends(&[0x18, 0x24])), [game, windows]);
        assert_eq!(search(ends(&[0x40, 0x24])), [through], "past a module that is too near the target");
        assert_eq!(search(ends(&[0x1024])), [(0xc0, vec![0x1024])], "farther than the largest offset");
        assert_eq!(search(ends(&[0x25])), []);
    }
}

#[test]
fn all_ways_through_a_pointer_are_found() {
    use scry_core::pointers::{Cut, Settings, find};
    for size in [8usize, 4] {
        let mut memory = Buffer::new(0x8000);
        let base = memory.base;
        let mut pointer = |at: usize, to: u64| memory.put(at, &to.to_le_bytes()[..size]);
        // One object with three pointers: near the target, still nearer, and back into itself.
        pointer(0x40, base + 0x3000);
        pointer(0x3010, base + 0x5000);
        pointer(0x3018, base + 0x5020);
        pointer(0x3020, base + 0x3010);
        // Round and round leads there as well, but never better than without.
        pointer(0x5008, base + 0x5000);
        pointer(0x5010, base + 0x3000);
        let module = Module { name: "game.exe".into(), path: String::new(), base, size: 0x1000 };
        let search = |settings: Settings| {
            find(&memory, &memory.region(), std::slice::from_ref(&module), size, base + 0x5024, &settings, &{
                Progress::default()
            })
        };
        let found = search(Settings::default());
        assert!(found.all.iter().all(|p| p.base == base + 0x40));
        let ways: Vec<_> = found.all.iter().map(|p| p.offsets.as_slice()).collect();
        assert_eq!(ways, [&[0x18, 4][..], &[0x10, 0x24], &[0x20, 8, 4], &[0x20, 0, 0x24]]);
        assert_eq!(found.cut, Cut::default());
        // Asked for by name, a round is found too.
        let round = search(Settings { ends: vec![0x10, 0x10, 0x10, 0x24], ..Default::default() });
        assert_eq!(round.all.iter().map(|p| p.offsets.as_slice()).collect::<Vec<_>>(), [[0x10, 0x10, 0x10, 0x24]]);
    }
}

#[test]
fn a_pointer_search_keeps_the_best_and_says_that_there_was_more() {
    use scry_core::pointers::{Cut, MOST_PLACES, MOST_WAYS, Settings, find};
    let search = |memory: &Buffer, target: u64| {
        let module = Module { name: "game.exe".into(), path: String::new(), base: memory.base, size: 0x1000 };
        let progress = Progress::default();
        find(memory, &memory.region(), &[module], 8, memory.base + target, &Settings::default(), &progress)
    };
    // 400 times 400 ways.
    let mut memory = Buffer::new(0x6000);
    let base = memory.base;
    memory.put(0x40, &(base + 0x2000).to_le_bytes());
    for i in 0..400 {
        memory.put(0x2000 + i * 8, &(base + 0x3000).to_le_bytes());
        memory.put(0x3000 + i * 8, &(base + 0x5000).to_le_bytes());
    }
    let found = search(&memory, 0x5000);
    assert_eq!((found.all.len(), found.cut), (MOST_WAYS, Cut { ways: true, places: None }));
    let sums: Vec<u64> = found.all.iter().map(|p| p.offsets.iter().sum()).collect();
    assert!(sums.is_sorted() && sums[0] == 0);
    // So many add up to at most this. Of those that add up to one step more only some had room.
    let fits = |most: u64| (0..400).map(|i| (most / 8 + 1).saturating_sub(i).min(400)).sum::<u64>();
    let last = sums[MOST_WAYS - 1];
    assert!(fits(last) >= MOST_WAYS as u64 && fits(last - 8) < MOST_WAYS as u64, "{last}");

    // More places than there is room for, and one that is closer than all of them.
    let mut memory = Buffer::new((MOST_PLACES + 0x1000) * 8);
    let target = memory.bytes.len() as u64 - 8;
    for at in (0x1000..memory.bytes.len() - 8).step_by(8) {
        memory.put(at, &(base + target - 0x100).to_le_bytes());
    }
    memory.put(0x40, &(base + 0x3000).to_le_bytes());
    memory.put(0x3f00, &(base + target - 8).to_le_bytes());
    let found = search(&memory, target);
    assert_eq!(found.cut.places, Some(1));
    assert!(found.all.iter().any(|p| (p.base - base, &p.offsets[..]) == (0x40, &[0xf00, 8])));
}
