//! A game with Mono in it, made up in a piece of memory: two assemblies as compilers write them, and Mono's own structs
//! around them. Where things are in those is unlike any real version, so nothing can rely on one.

use scry_core::process::Module;

const SIZE: usize = 0x40000;
/// The program and its functions, then all else.
const MODULE: usize = 0x2000;

pub struct Game {
    pub bytes: Vec<u8>,
    pub base: u64,
    pub word: usize,
    pub modules: Vec<Module>,
    end: usize,
}

/// The type of a field, as the file has it.
pub const INT: &[u8] = &[6, 0x08];
pub const FLOAT: &[u8] = &[6, 0x0c];
/// The first type its class was given.
const GIVEN: &[u8] = &[6, 0x13, 0];
/// The struct `Vec`, line 7 of the game's assembly.
const VEC: &[u8] = &[6, 0x11, 7 << 2];

const STATIC: u16 = 0x10;
const CONST: u16 = 0x50;

/// Name, whether static, type, and where it is.
type Field = (&'static str, u16, &'static [u8], i32);

struct Class {
    namespace: &'static str,
    name: String,
    /// The value of that column: a line of this file, one of the other file, or a type made of others.
    parent: usize,
    fields: &'static [Field],
    is_used: bool,
}

fn class(namespace: &'static str, name: &str, parent: usize, fields: &'static [Field]) -> Class {
    Class { namespace, name: name.into(), parent, fields, is_used: true }
}

const fn here(line: usize) -> usize {
    line << 2
}
const fn other(line: usize) -> usize {
    line << 2 | 1
}
const MADE: usize = 1 << 2 | 2;

/// The core library: enough classes to find out how Mono is built.
fn core() -> Vec<Class> {
    let mut out = vec![
        class("System", "Object", 0, &[]),
        class("System", "ValueType", here(1), &[]),
        class("System", "Enum", here(2), &[]),
    ];
    for i in 0..60 {
        let parent = if i < 3 { 1 } else { 4 + i % 3 };
        out.push(class(
            "System",
            &format!("Part{i}"),
            here(parent),
            &[("first", 0, INT, 0x18), ("second", 0, INT, 0x1c)],
        ));
    }
    out
}

fn own() -> Vec<Class> {
    let unused = Class { is_used: false, ..class("Game", "Never", other(1), &[("used", STATIC, INT, 0)]) };
    vec![
        class("", "<Module>", 0, &[]),
        class(
            "Game",
            "Unit",
            other(1),
            &[("hp", 0, INT, 0x18), ("alive", STATIC, INT, 4), ("MAX", CONST, INT, 0), ("mine", STATIC, INT, -1)],
        ),
        class(
            "Game",
            "Player",
            here(2),
            &[("position", 0, VEC, 0x20), ("gold", STATIC, INT, 8), ("<Main>k__BackingField", STATIC, &[6, 0x1c], 16)],
        ),
        class("Game", "Singleton`1", other(1), &[("instance", STATIC, GIVEN, 0), ("count", STATIC, INT, 8)]),
        class("Game", "Manager", MADE, &[("level", 0, FLOAT, 0x18)]),
        unused,
        class("Game", "Vec", other(2), &[("x", 0, FLOAT, 0x10), ("y", 0, FLOAT, 0x14)]),
        class("Game", "GOLD", other(1), &[("Value", STATIC, INT, 0)]),
        class("Game", "Gold", other(1), &[("Value", STATIC, INT, 0)]),
        class("Other", "Unit", other(1), &[("alive", STATIC, INT, 0)]),
        class("", "Stats", other(1), &[("total", STATIC, INT, 0)]),
    ]
}

/// Name and signature. `Update` of `Player` is the one of them that the game has compiled, as is the last of `Unit`.
fn methods_of(class: &Class) -> &'static [(&'static str, &'static [u8])] {
    /// `void (int, ref int, string)`.
    const THREE: &[u8] = &[0, 3, 0x01, 0x08, 0x10, 0x08, 0x0e];
    const NONE: &[u8] = &[0, 0, 0x01];
    match (class.namespace, class.name.as_str()) {
        ("Game", "Unit") => &[("Wake", NONE), ("Walk", NONE), ("Rest", NONE), ("Sleep", NONE), ("Hurt", NONE)],
        ("Game", "Player") => &[("Update", NONE), ("Add", THREE)],
        ("System", name) if name.starts_with("Part") => &[("Do", NONE)],
        _ => &[],
    }
}

/// The part of an assembly with its names, ECMA-335 II.24.
fn metadata(name: &str, classes: &[Class], is_own: bool) -> Vec<u8> {
    let mut texts = vec![0u8];
    let mut text = |s: &str| {
        texts.extend(s.as_bytes());
        texts.push(0);
        (texts.len() - s.len() - 1) as u16
    };
    let mut blobs = vec![0u8];
    let mut blob = |b: &[u8]| {
        blobs.push(b.len() as u8);
        blobs.extend(b);
        (blobs.len() - b.len() - 1) as u16
    };
    let (mut types, mut fields, mut next) = (Vec::new(), Vec::new(), 1u16);
    let mut methods = Vec::new();
    let mut next_method = 1u16;
    for c in classes {
        types.extend(0u32.to_le_bytes());
        let first_method = next_method;
        for (name, sig) in methods_of(c) {
            // Where its code is in the file: somewhere, so that it has code. `Player.Update` has some: see `file`.
            let rva: u32 = if *name == "Update" { 0x1010 } else { 0x100 };
            methods.extend(rva.to_le_bytes());
            for column in [0, 0, text(name), blob(sig), 1] {
                methods.extend(column.to_le_bytes());
            }
            next_method += 1;
        }
        for column in [text(&c.name), text(c.namespace), c.parent as u16, next, first_method] {
            types.extend(column.to_le_bytes());
        }
        for (name, flags, sig, _) in c.fields {
            for column in [*flags, text(name), blob(sig)] {
                fields.extend(column.to_le_bytes());
            }
            next += 1;
        }
    }
    let words = |all: &[u16]| all.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    // Each table: its number, how many lines, and those.
    let mut tables = vec![(0x02, classes.len(), types), (0x04, (next - 1) as usize, fields)];
    if next_method > 1 {
        tables.push((0x06, (next_method - 1) as usize, methods));
    }
    let version = [0u16; 8];
    if is_own {
        let system = text("System");
        let refs = [[1 << 2 | 2, text("Object"), system], [1 << 2 | 2, text("ValueType"), system]].concat();
        tables.insert(0, (0x01, 2, words(&refs)));
        // Singleton<Manager>: lines 4 and 5.
        tables.push((0x1b, 1, words(&[blob(&[0x15, 0x12, 4 << 2, 1, 0x12, 5 << 2])])));
    }
    tables.push((0x20, 1, words(&[&version[..], &[0, text(name), 0]].concat())));
    if is_own {
        tables.push((0x23, 1, words(&[&version[..6], &[0, text("mscorlib"), 0, 0]].concat())));
        // Stats is inside Player.
        tables.push((0x29, 1, words(&[11, 3])));
    }
    let there = tables.iter().fold(0u64, |all, t| all | 1 << t.0);
    let mut stream = [0u8, 0, 0, 0, 2, 0, 0, 1].to_vec();
    stream.extend(there.to_le_bytes());
    stream.extend(0u64.to_le_bytes());
    tables.iter().for_each(|t| stream.extend((t.1 as u32).to_le_bytes()));
    tables.iter().for_each(|t| stream.extend(&t.2));

    // The one text that is written in code: its length in bytes, two for each letter, and a last one.
    let mut said = vec![0u8];
    let wide: Vec<u8> = "Not enough gold".encode_utf16().flat_map(u16::to_le_bytes).collect();
    said.push(wide.len() as u8 + 1);
    said.extend(wide);
    said.push(0);

    let mut out = b"BSJB\x01\0\x01\0\0\0\0\0\x04\0\0\0v4.0\0\0\x04\0".to_vec();
    let mut at = out.len() + 12 + 20 + 16 + 12;
    let parts: [(&[u8], &[u8]); 4] =
        [(b"#~\0\0", &stream), (b"#Strings\0\0\0\0", &texts), (b"#Blob\0\0\0", &blobs), (b"#US\0", &said)];
    for (name, part) in parts {
        out.extend((at as u32).to_le_bytes());
        out.extend((part.len() as u32).to_le_bytes());
        out.extend(name);
        at += part.len();
    }
    parts.iter().for_each(|(_, part)| out.extend(*part));
    out
}

/// A file with that in it. `is_loaded`: laid out as Windows does it with a program it runs.
fn file(metadata: &[u8], is_loaded: bool) -> Vec<u8> {
    const RVA: usize = 0x1000;
    let at = if is_loaded { RVA } else { 0x200 };
    let mut out = vec![0; at + 0x20 + metadata.len()];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    let four = |n: usize| (n as u32).to_le_bytes();
    put(0, b"MZ");
    put(0x3c, &four(0x80));
    put(0x80, b"PE\0\0");
    put(0x86, &[1, 0]);
    put(0x94, &[0xe0, 0]);
    put(0x98, &[0x0b, 1]);
    // Of its directories the one of .NET.
    put(0x98 + 0x60 + 14 * 8, &four(RVA));
    let section = 0x98 + 0xe0;
    let size = 0x20 + metadata.len();
    [(8, size), (12, RVA), (16, size), (20, 0x200)].iter().for_each(|(k, n)| put(section + k, &four(*n)));
    // A method of 6 bytes: loads the first text, and returns.
    put(at + 0x10, &[6 << 2 | 2, 0x72, 1, 0, 0, 0x70, 0x2a]);
    put(at + 8, &four(RVA + 0x20));
    put(at + 12, &four(metadata.len()));
    put(at + 0x20, metadata);
    out
}

/// Where things are in this made-up version, in words.
mod at {
    pub const ASSEMBLIES: usize = 21;
    pub const IMAGE: usize = 9;
    pub const RAW: usize = 3;
    pub const CACHE: usize = 40;
    pub const PARENT: usize = 5;
    pub const FIELDS: usize = 19;
    pub const RUNTIME: usize = 23;
    pub const NEXT: usize = 29;
    pub const METHODS: usize = 33;
    /// In a domain.
    pub const COMPILED: usize = 30;
    /// In a table of methods.
    pub const STATICS: usize = 11;
}
/// In bytes.
const TOKEN: usize = 0x68;

impl Game {
    /// At this address, or at that of its own memory.
    pub fn new(base: Option<u64>, is_64: bool) -> Game {
        let bytes = vec![0; SIZE + 0x1000];
        let own = bytes.as_ptr() as u64;
        // Nothing starts at an odd place.
        let base = base.unwrap_or(own);
        let end = MODULE + (own.next_multiple_of(0x1000) - own) as usize % 0x1000;
        let module = Module { name: "mono-made-up.dll".into(), path: String::new(), base, size: MODULE as u64 };
        let mut game = Game { bytes, base, word: if is_64 { 8 } else { 4 }, modules: vec![module], end };
        game.fill();
        game
    }

    fn put(&mut self, at: u64, bytes: &[u8]) {
        let at = (at - self.base) as usize;
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A word of a struct.
    pub fn set(&mut self, at: u64, word: usize, value: u64) {
        let size = self.word;
        self.put(at + (word * size) as u64, &value.to_le_bytes()[..size]);
    }

    fn set_number(&mut self, at: u64, value: i32) {
        self.put(at, &value.to_le_bytes());
    }

    fn room(&mut self, size: usize) -> u64 {
        let at = self.end.next_multiple_of(16);
        self.end = at + size;
        assert!(self.end <= SIZE);
        self.base + at as u64
    }

    fn structure(&mut self, words: usize) -> u64 {
        self.room(words * self.word)
    }

    fn text(&mut self, text: &str) -> u64 {
        let at = self.room(text.len() + 1);
        self.put(at, text.as_bytes());
        at
    }

    /// Reads a word from its argument and returns it, or with `far` only says where that is.
    fn getter(&self, offset: usize, is_far: bool, is_half: bool) -> Vec<u8> {
        let offset = (offset as u32).to_le_bytes();
        let mut code = match (self.word, is_far) {
            (8, true) => vec![0x48, 0x8d, 0x81],
            (8, false) if is_half => vec![0x8b, 0x81],
            (8, false) => vec![0x48, 0x8b, 0x81],
            // mov eax, [esp+4]; then the same with that.
            (_, true) => vec![0x8b, 0x44, 0x24, 4, 0x8d, 0x80],
            _ => vec![0x8b, 0x44, 0x24, 4, 0x8b, 0x80],
        };
        code.extend(offset);
        code.push(0xc3);
        code
    }

    fn fill(&mut self) {
        let base = self.base;
        let global = base + 0x1800;
        let mut root = if self.word == 8 { vec![0x48, 0x8b, 0x05] } else { vec![0xa1] };
        let to = if self.word == 8 { 0x1800 - 0x1007u32 } else { global as u32 };
        root.extend(to.to_le_bytes());
        root.push(0xc3);
        self.put(base + 0x1000, &root);
        let code = self.getter(at::STATICS * self.word, false, false);
        self.put(base + 0x1100, &code);
        let code = self.getter(TOKEN, false, true);
        self.put(base + 0x1200, &code);
        let code = self.getter(at::NEXT * self.word, true, false);
        self.put(base + 0x1300, &code);
        self.exports(&[("mono_get_root_domain", 0x1000), ("mono_vtable_get_static_field_data", 0x1100)]);

        let domain = self.structure(64);
        self.set(global, 0, domain);
        // Something else that begins like a list.
        let (node, item) = (self.structure(2), self.structure(32));
        self.set(node, 0, item);
        self.set(domain, 7, node);

        let core = core();
        let file_of_core = file(&metadata("mscorlib", &core, false), true);
        let (first, classes) = self.assembly(&file_of_core, &core, domain, &[]);
        let own = own();
        let file_of_own = file(&metadata("Assembly-CSharp", &own, true), false);
        let (second, made) = self.assembly(&file_of_own, &own, domain, &classes);
        self.compiled(domain, &made);
        self.set(domain, at::ASSEMBLIES, first);
        self.set(first, 1, second);
    }

    /// The table of compiled methods: one of `Unit` and one of `Player` in one line, and one that has no number.
    fn compiled(&mut self, domain: u64, classes: &[u64]) {
        let next = self.getter(self.word, true, false);
        self.put(self.base + 0x1400, &next);
        for (i, code) in [0x1300u64, 0x1200, 0x1400].into_iter().enumerate() {
            self.set(domain, at::COMPILED + i, self.base + code);
        }
        let numbers = domain + ((at::COMPILED + 3) * self.word) as u64;
        let table = self.structure(3);
        self.set_number(numbers, 3);
        self.set_number(numbers + 4, 3);
        self.set(numbers + 8, 0, table);
        let mut last = 0;
        let (hurt, wrapper) = (self.method(classes[1], 0x0600_0005), self.method(classes[2], 0));
        let update = self.word_at(self.word_at(classes[2] + (at::METHODS * self.word) as u64));
        for (method, start) in [(hurt, 0x7_0000), (wrapper, 0x7_1000), (update, 0x7_2000)] {
            let entry = self.structure(8);
            self.set(entry, 0, method);
            self.set(entry, 1, last);
            self.set(entry, 2, start);
            self.set_number(entry + 3 * self.word as u64 + 4, 0x40);
            last = entry;
        }
        self.set(table, 1, last);
    }

    fn exports(&mut self, all: &[(&str, u32)]) {
        let base = self.base;
        let four = |n: u32| n.to_le_bytes();
        self.put(base + 0x3c, &four(0x80));
        let (magic, directory) = if self.word == 8 { ([0x0b, 2], 0x70) } else { ([0x0b, 1], 0x60) };
        self.put(base + 0x98, &magic);
        self.put(base + 0x98 + directory, &four(0x400));
        self.put(base + 0x98 + directory + 4, &four(0x100));
        self.put(base + 0x418, &four(all.len() as u32));
        for (i, table) in [0x500, 0x540, 0x580].iter().enumerate() {
            self.put(base + 0x41c + i as u64 * 4, &four(*table));
        }
        for (i, (name, at)) in all.iter().enumerate() {
            let i = i as u64;
            self.put(base + 0x500 + i * 4, &four(*at));
            self.put(base + 0x540 + i * 4, &four(0x600 + i as u32 * 0x40));
            self.put(base + 0x580 + i * 2, &(i as u16).to_le_bytes());
            self.put(base + 0x600 + i * 0x40, name.as_bytes());
        }
    }

    /// The line of a list with it, and its classes.
    fn assembly(&mut self, file: &[u8], classes: &[Class], domain: u64, core: &[u64]) -> (u64, Vec<u64>) {
        let raw = self.room(file.len());
        self.put(raw, file);
        let (node, assembly, image) = (self.structure(2), self.structure(32), self.structure(64));
        self.set(node, 0, assembly);
        self.set(assembly, at::IMAGE, image);
        self.set(image, at::RAW, raw);
        // Fewer lines than classes, so that some share one.
        let count = 7;
        let table = self.structure(count);
        for (i, code) in [0x1300u64, 0x1200, 0x1300].into_iter().enumerate() {
            self.set(image, at::CACHE + i, self.base + code);
        }
        let numbers = image + ((at::CACHE + 3) * self.word) as u64;
        self.set_number(numbers, count as i32);
        self.set_number(numbers + 4, classes.len() as i32);
        self.set(numbers + 8, 0, table);

        let made: Vec<u64> = classes.iter().map(|_| self.structure(64)).collect();
        let mut token = 0x0600_0001;
        for (class, at) in classes.iter().zip(&made) {
            let count = methods_of(class).len();
            // Mono has not needed those of `Unit` yet.
            if count > 0 && class.name != "Unit" {
                let list = self.structure(count + 1);
                for i in 0..count {
                    let method = self.method(*at, token + i as i32);
                    self.set(list, i, method);
                }
                self.set(*at, at::METHODS, list);
            }
            token += count as i32;
        }
        for (i, class) in classes.iter().enumerate().filter(|(_, c)| c.is_used) {
            let parent = match (class.parent & 3, class.parent >> 2) {
                (_, 0) => 0,
                (0, line) => made[line - 1],
                (1, line) => core[line - 1],
                _ => {
                    // One of its own, made from the generic one.
                    let made = self.structure(64);
                    self.class(made, core[0], classes[3].fields, domain);
                    made
                }
            };
            self.class(made[i], parent, class.fields, domain);
            self.set_number(made[i] + TOKEN as u64, 0x0200_0001 + i as i32);
            let line = table + ((0x0200_0001 + i) % count * self.word) as u64;
            let at = (line - self.base) as usize;
            let before = self.bytes[at..at + self.word].to_vec();
            self.put(made[i] + (at::NEXT * self.word) as u64, &before);
            self.set(line, 0, made[i]);
        }
        (node, made)
    }

    fn method(&mut self, class: u64, token: i32) -> u64 {
        let method = self.structure(4);
        self.set_number(method + 4, token);
        self.put(method + 8, &class.to_le_bytes()[..self.word]);
        method
    }

    fn word_at(&self, at: u64) -> u64 {
        let at = (at - self.base) as usize;
        let mut word = [0; 8];
        word[..self.word].copy_from_slice(&self.bytes[at..at + self.word]);
        u64::from_le_bytes(word)
    }

    fn class(&mut self, class: u64, parent: u64, fields: &[Field], domain: u64) {
        self.set(class, at::PARENT, parent);
        let list = self.structure(fields.len().max(1) * 4);
        for (i, (name, _, _, offset)) in fields.iter().enumerate() {
            let field = list + (i * 4 * self.word) as u64;
            let (kind, name) = (self.structure(2), self.text(name));
            self.set(field, 0, kind);
            self.set(field, 1, name);
            self.set(field, 2, class);
            self.set_number(field + 3 * self.word as u64, *offset);
        }
        if !fields.is_empty() {
            self.set(class, at::FIELDS, list);
        }
        let (runtime, methods, statics) = (self.structure(2), self.structure(16), self.structure(8));
        self.set(class, at::RUNTIME, runtime);
        self.set(runtime, 1, methods);
        self.set(methods, 0, class);
        self.set(methods, 2, domain);
        self.set(methods, at::STATICS, statics);
    }
}
