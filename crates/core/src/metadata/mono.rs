//! Mono, as in Unity games that are not made with IL2CPP.
//!
//! Where things are in its structs differs between versions, and between 32 and 64 bit. So nothing here is a table of
//! versions: Mono's own small functions say it (`getter`), and for the rest we look where the names are that we know
//! from the assemblies. Of the core library some hundred classes are in use from the start, which is plenty to tell a
//! match from chance. What stays the same in all of them, from Mono's sources (`metadata/domain-internals.h`,
//! `class-internals.h`, `object-internals.h`):
//!
//! - a list has the item first, then the next one;
//! - an image keeps its classes in a table: three functions, two numbers, and where the lines are;
//! - a field is its type, name, class and offset;
//! - what a class has at run time is a number of domains, then its table of methods for each; such a table begins with
//!   its class, and has its domain in third place.

use super::assembly::{Assembly, Sig, read_metadata};
use super::getter::Getter;
use super::{Compiled, Fail, Field, Framework, Home, Metadata, Place, Reader};

mod jit;
use crate::process::Module;
use crate::scan::Progress;
use crate::{Memory, exports};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;

const MOST_ASSEMBLIES: usize = 4096;
const MOST_LOADED: usize = 1 << 20;
/// The classes of one line of the table. There are about as many lines as classes.
const MOST_IN_LINE: usize = 10_000;
const MOST_DOMAINS: u64 = 64;
/// How far into each struct we look.
const DOMAIN: usize = 0x600;
const IMAGE: usize = 0x1000;
const CLASS: usize = 0x200;
/// So many classes have to agree on where something is.
const ENOUGH: usize = 3;

pub fn module(modules: &[Module]) -> Option<&Module> {
    // Not MonoPosixHelper.dll, which .NET programs may have too.
    let is_mono = |name: &str| {
        name == "mono.dll"
            || name.ends_with(".dll")
                && ["mono-", "monosgen-", "libmono-", "libmonosgen-"].iter().any(|start| name.starts_with(start))
    };
    modules.iter().find(|m| is_mono(&m.name.to_lowercase()))
}

/// The game's memory in words of its size.
#[derive(Clone, Copy)]
struct Words<'a> {
    memory: &'a dyn Memory,
    word: usize,
}

impl Words<'_> {
    fn number(&self, at: u64, size: usize) -> Option<u64> {
        let mut raw = [0; 8];
        self.memory.read(at, raw.get_mut(..size)?).then(|| u64::from_le_bytes(raw))
    }

    fn pointer(&self, at: u64) -> Option<u64> {
        self.number(at, self.word).filter(|to| self.is_pointer(*to))
    }

    fn after(&self, at: u64, words: usize) -> u64 {
        at.wrapping_add((words * self.word) as u64)
    }

    /// Whether it can be one: something is there only if it can be read.
    fn is_pointer(&self, value: u64) -> bool {
        value >= 0x10000 && value.is_multiple_of(4) && value < 1 << 47
    }

    /// All words of a stretch, zero where it cannot be read.
    fn block(&self, at: u64, len: usize) -> Vec<u64> {
        let mut raw = vec![0; len];
        self.memory.read_parts(at, &mut raw);
        raw.chunks_exact(self.word).map(|w| w.iter().rev().fold(0, |all, b| all << 8 | *b as u64)).collect()
    }

    fn is_text(&self, at: u64, text: &str) -> bool {
        self.memory
            .read_vec(at, text.len() + 1)
            .is_some_and(|there| there.split_last().is_some_and(|(end, start)| *end == 0 && start == text.as_bytes()))
    }

    /// The items of a list, which may go round in circles.
    fn list(&self, first: u64) -> Vec<u64> {
        let (mut out, mut node) = (Vec::new(), first);
        while self.is_pointer(node) && out.len() < MOST_ASSEMBLIES {
            let [item, next] = self.block(node, 2 * self.word)[..] else { break };
            out.push(item);
            node = next;
        }
        out
    }
}

/// Where the parts are that we need, from the start of their struct.
#[derive(Debug, Default)]
struct Layout {
    /// The list of assemblies in a domain.
    assemblies: u64,
    /// In an assembly.
    image: u64,
    /// The assembly's file, in an image.
    raw: u64,
    cache: Cache,
    /// In a class.
    parent: u64,
    fields: u64,
    runtime: u64,
    /// Of its file, in a class.
    image_of: Option<u64>,
    /// The list of its methods, in a class. None when it is not there as we know it.
    methods: Option<u64>,
    /// In a domain: what is compiled. None when it is not there as we know it.
    jit: Option<jit::Table>,
}

/// An image's table of the classes that are in use.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cache {
    at: u64,
    /// In a class: its number, and the next one of the same line.
    token: u64,
    next: u64,
}

struct Mono {
    word: usize,
    layout: Layout,
    /// Mono's function that says where the static fields of a class are.
    statics: Getter,
    domains: Vec<u64>,
    /// What was loaded back then.
    loaded: Vec<u64>,
    images: Vec<u64>,
    /// The domain that each of those is in.
    homes: Vec<u64>,
    /// The image and line of each class.
    classes: Vec<(u32, u32)>,
}

const TYPE_DEF: u64 = 0x0200_0000;
const METHOD_DEF: u32 = 0x06;

impl Cache {
    fn find(w: Words, image: u64, module: &Module) -> Option<Cache> {
        let block = w.block(image, IMAGE);
        let is_code = |at: u64| at >= module.base && at - module.base < module.size;
        // Two numbers of four bytes come after the functions.
        let numbers = 8 / w.word;
        (0..block.len() - 3 - numbers).find_map(|i| {
            if !block[i..i + 3].iter().all(|at| is_code(*at)) || !w.is_pointer(block[i + 3 + numbers]) {
                return None;
            }
            let getter = |at| Getter::new(w.memory, at, w.word == 8);
            let (token, next) = (getter(block[i + 1])?.offset()?, getter(block[i + 2])?.distance()?);
            let found = Cache { at: (i * w.word) as u64, token, next };
            // The first class tells whether it is one of classes.
            let first = found.lines(w, image)?.into_iter().find(|class| *class != 0);
            let is_it = first.is_none_or(|class| w.number(class + token, 4).is_some_and(|t| t >> 24 == 2));
            is_it.then_some(found)
        })
    }

    /// How many lines there are, and where. It moves when it grows.
    fn table(&self, w: Words, image: u64) -> Option<(u64, u64)> {
        let at = w.after(image + self.at, 3);
        let count = w.number(at, 4).filter(|count| (1..=MOST_LOADED as u64).contains(count))?;
        Some((count, w.pointer(at + 8)?))
    }

    /// The first class of each line.
    fn lines(&self, w: Words, image: u64) -> Option<Vec<u64>> {
        let (count, table) = self.table(w, image)?;
        Some(w.block(table, count as usize * w.word))
    }

    /// The class with this number, if the game uses it already.
    fn class(&self, w: Words, image: u64, token: u64) -> Option<u64> {
        let (count, table) = self.table(w, image)?;
        let mut class = w.pointer(w.after(table, (token % count) as usize))?;
        for _ in 0..MOST_IN_LINE {
            if w.number(class + self.token, 4)? == token {
                return Some(class);
            }
            class = w.pointer(class + self.next)?;
        }
        None
    }

    /// All classes in use, with their line in the assembly. An error when they are not where `class` looks.
    fn all(&self, w: Words, image: u64) -> Result<Vec<(usize, u64)>, Fail> {
        let lines = self.lines(w, image).ok_or(Fail::NotYet)?;
        let mut out = Vec::new();
        for (i, first) in lines.iter().enumerate() {
            let mut class = *first;
            for _ in 0..MOST_IN_LINE {
                if !w.is_pointer(class) || out.len() == MOST_LOADED {
                    break;
                }
                let Some(token) = w.number(class + self.token, 4) else { break };
                if token >> 24 != 2 || token % lines.len() as u64 != i as u64 {
                    return Err(Fail::Unknown("how Mono keeps its classes".into()));
                }
                out.push(((token & 0xff_ffff) as usize, class));
                class = w.pointer(class + self.next).unwrap_or(0);
            }
        }
        Ok(out)
    }
}

/// Where most of them say something is, if enough do. Each says it for one class, and may name several places.
fn agreed(votes: impl Iterator<Item = Vec<usize>>, word: usize) -> Option<u64> {
    let mut counts: HashMap<usize, usize> = HashMap::new();
    votes.flatten().for_each(|place| *counts.entry(place).or_default() += 1);
    let best = counts.into_iter().max_by_key(|(place, count)| (*count, std::cmp::Reverse(*place)))?;
    (best.1 >= ENOUGH).then_some((best.0 * word) as u64)
}

impl Layout {
    /// The list of assemblies, and the way from there to a file.
    fn find(w: Words, domain: u64, module: &Module) -> Option<Layout> {
        let starts_file = |at: u64| {
            let is_file = || {
                let head = w.memory.read_vec(at, 0x40)?;
                let pe = u32::from_le_bytes(head[0x3c..].try_into().ok()?) as u64;
                Some(head.starts_with(b"MZ") && pe < 0x10000 && w.memory.read_vec(at + pe, 4)? == b"PE\0\0")
            };
            w.is_pointer(at) && is_file().unwrap_or(false)
        };
        w.block(domain, DOMAIN).into_iter().enumerate().find_map(|(i, list)| {
            let assembly = w.pointer(Some(list).filter(|list| w.is_pointer(*list))?)?;
            w.block(assembly, 0x100).into_iter().enumerate().find_map(|(j, image)| {
                if !w.is_pointer(image) {
                    return None;
                }
                let raw = w.block(image, 0x80).into_iter().position(starts_file)?;
                let cache = Cache::find(w, image, module)?;
                let at = |i: usize| (i * w.word) as u64;
                Some(Layout { assemblies: at(i), image: at(j), raw: at(raw), cache, ..Default::default() })
            })
        })
    }

    /// Where the parts of a class are, from those of the core library.
    fn find_in_classes(&mut self, w: Words, image: u64, core: &Assembly, domain: u64) -> Result<(), Fail> {
        let all = self.cache.all(w, image)?;
        let by_line: HashMap<usize, u64> = all.iter().copied().collect();
        let names: HashMap<(&str, &str), usize> =
            core.classes.iter().enumerate().map(|(i, c)| ((&*c.namespace, &*c.name), i + 1)).collect();
        let blocks: Vec<_> = all
            .iter()
            .take(400)
            .filter_map(|(line, class)| Some((core.classes.get(line.checked_sub(1)?)?, *class, w.block(*class, CLASS))))
            .collect();
        let places = |block: &[u64], fits: &dyn Fn(u64) -> bool| -> Vec<usize> {
            (0..block.len()).filter(|i| w.is_pointer(block[*i]) && fits(block[*i])).collect()
        };
        let parents = blocks.iter().filter_map(|(raw, _, block)| {
            let Some(Sig::Class { name, .. }) = &raw.parent else { return None };
            let line = names.get(&name.path.rsplit_once('.')?)?;
            let parent = *by_line.get(line)?;
            Some(places(block, &|at| at == parent))
        });
        let parent = agreed(parents, w.word);
        let fields = blocks.iter().filter(|(raw, ..)| !raw.fields.is_empty()).map(|(raw, class, block)| {
            places(block, &|at| {
                let count = raw.fields.len().min(2);
                let found = w.block(at, count * 4 * w.word);
                found.as_chunks::<4>().0.iter().zip(&raw.fields).all(|(there, field)| {
                    there[2] == *class && w.is_pointer(there[0]) && w.is_text(there[1], &field.name)
                })
            })
        });
        let fields = agreed(fields, w.word);
        let runtimes = blocks.iter().map(|(_, class, block)| {
            places(block, &|at| {
                let methods = w.pointer(w.after(at, 1));
                methods.is_some_and(|m| w.pointer(m) == Some(*class) && w.pointer(w.after(m, 2)) == Some(domain))
            })
        });
        let runtime = agreed(runtimes, w.word);
        let methods = blocks.iter().filter(|(raw, ..)| !raw.methods.is_empty()).map(|(_, class, block)| {
            places(block, &|at| w.pointer(at).is_some_and(|method| token_of(w, method, *class).is_some()))
        });
        self.methods = agreed(methods, w.word);
        self.image_of = agreed(blocks.iter().map(|(.., block)| places(block, &|at| at == image)), w.word);
        let missing = match (parent, fields, runtime) {
            (Some(parent), Some(fields), Some(runtime)) => {
                (self.parent, self.fields, self.runtime) = (parent, fields, runtime);
                return Ok(());
            }
            // It has only just begun.
            _ if all.len() < 50 => return Err(Fail::NotYet),
            (None, ..) => "the parent of a class",
            (_, None, _) => "the fields of a class",
            _ => "the static fields of a class",
        };
        Err(Fail::Unknown(missing.into()))
    }
}

/// What the assemblies of the game say.
#[derive(Default)]
struct Files {
    /// Every assembly of every domain, as Mono knows it.
    loaded: Vec<u64>,
    /// Those with a file, and what is in it.
    images: Vec<u64>,
    homes: Vec<u64>,
    assemblies: Vec<Assembly>,
}

impl Files {
    fn add(&mut self, w: Words, layout: &Layout, domain: u64, progress: &Progress) -> Result<(), Fail> {
        let all = w.list(w.pointer(domain + layout.assemblies).unwrap_or(0));
        for assembly in &all {
            if progress.cancel.load(Relaxed) {
                return Err(Fail::Cancelled);
            }
            // Those that the game makes up while it runs have no file.
            let image = w.pointer(assembly.wrapping_add(layout.image)).filter(|i| !self.images.contains(i));
            let raw = image.and_then(|image| read_metadata(w.memory, w.pointer(image + layout.raw)?));
            let parsed = raw.and_then(|(raw, places)| Assembly::parse(&raw, &|rva| places.code(w.memory, rva)));
            if let (Some(image), Some(assembly)) = (image, parsed) {
                self.images.push(image);
                self.homes.push(domain);
                self.assemblies.push(assembly);
            }
        }
        self.loaded.extend(all);
        Ok(())
    }
}

pub fn read(
    memory: &dyn Memory,
    modules: &[Module],
    pointer_size: usize,
    progress: &Progress,
) -> Result<Metadata, Fail> {
    let unknown = |what: &str| Fail::Unknown(what.into());
    let w = Words { memory, word: pointer_size };
    let module = module(modules).ok_or(unknown("Mono itself"))?;
    let getter = |name: &str| {
        let at = exports::find(memory, modules, &format!("{}.{name}", module.name));
        at.and_then(|at| Getter::new(memory, at, pointer_size == 8)).ok_or(unknown(name))
    };
    let root = getter("mono_get_root_domain")?.run(0, &mut |at, size| w.number(at, size));
    let root = root.ok_or(unknown("the domain of the game"))?;
    if root == 0 {
        return Err(Fail::NotYet);
    }
    let statics = getter("mono_vtable_get_static_field_data")?;
    // Right after its start there is a domain with nothing in it.
    let mut layout = Layout::find(w, root, module).ok_or(unknown("the list of assemblies"))?;
    let mut files = Files::default();
    files.add(w, &layout, root, progress)?;

    let is_object = |c: &super::assembly::RawClass| c.namespace == "System" && c.name == "Object" && c.parent.is_none();
    let core = files.assemblies.iter().enumerate().find_map(|(i, a)| Some((i, a.classes.iter().position(is_object)?)));
    let (core, object) = core.ok_or(unknown("the core library"))?;
    layout.find_in_classes(w, files.images[core], &files.assemblies[core], root)?;
    layout.jit = jit::Table::find(w, root, module);

    // Every domain that is in use has that class.
    let mut domains = vec![root];
    let object = layout.cache.class(w, files.images[core], TYPE_DEF | (object as u64 + 1));
    for (domain, _) in object.map(|object| method_tables(w, &layout, object)).unwrap_or_default() {
        if !domains.contains(&domain) {
            domains.push(domain);
            files.add(w, &layout, domain, progress)?;
        }
    }
    let Files { loaded, images, homes, assemblies } = files;
    let lines = |(i, a): (usize, &Assembly)| (1..=a.classes.len() as u32).map(move |line| (i as u32, line));
    let classes: Vec<(u32, u32)> = assemblies.iter().enumerate().flat_map(lines).collect();
    let mono = Mono { word: pointer_size, layout, statics, domains, loaded, images, homes, classes };
    Ok(Metadata::new(Framework::Mono, assemblies, Box::new(mono)))
}

/// The number of a method of this class: it begins with two flags of 2 bytes, that, and its class.
fn token_of(w: Words, method: u64, class: u64) -> Option<u32> {
    let token = w.number(method + 4, 4)? as u32;
    (token >> 24 == METHOD_DEF && w.pointer(method + 8)? == class).then_some(token)
}

/// The table of methods of a class in each domain that uses it, with that domain. Its static fields come from there.
fn method_tables(w: Words, layout: &Layout, class: u64) -> Vec<(u64, u64)> {
    let Some(runtime) = w.pointer(class + layout.runtime) else { return Vec::new() };
    let last = w.number(runtime, 2).unwrap_or(0).min(MOST_DOMAINS);
    let table = |i: u64| {
        let table = w.pointer(w.after(runtime, 1 + i as usize))?;
        (w.pointer(table)? == class).then_some((w.pointer(w.after(table, 2))?, table))
    };
    (0..=last).filter_map(table).collect()
}

impl Mono {
    fn statics(&self, w: Words, class: u64) -> Option<u64> {
        // A game with a domain of its own runs in there, and only the core library is in the first one as well.
        let (_, table) = method_tables(w, &self.layout, class).pop()?;
        let found = self.statics.run(table, &mut |at, size| w.number(at, size))?;
        w.is_pointer(found).then_some(found)
    }

    fn table_of(&self, w: Words, class: u64) -> Option<u64> {
        method_tables(w, &self.layout, class).pop().map(|(_, table)| table).filter(|table| w.is_pointer(*table))
    }

    fn words<'a>(&self, memory: &'a dyn Memory) -> Words<'a> {
        Words { memory, word: self.word }
    }
}

impl Reader for Mono {
    fn handle(&self, memory: &dyn Memory, class: usize) -> Option<u64> {
        let (image, line) = *self.classes.get(class)?;
        self.layout.cache.class(self.words(memory), self.images[image as usize], TYPE_DEF | line as u64)
    }

    fn parent(&self, memory: &dyn Memory, handle: u64) -> Option<u64> {
        self.words(memory).pointer(handle + self.layout.parent)
    }

    fn places(&self, memory: &dyn Memory, handle: u64, fields: &[Field]) -> Vec<Place> {
        const MOST: usize = 100_000;
        let w = self.words(memory);
        let Some(at) = w.pointer(handle + self.layout.fields) else { return Vec::new() };
        let there = w.block(at, fields.len().min(MOST) * 4 * self.word);
        let statics = fields.iter().any(|f| f.is_static).then(|| self.statics(w, handle)).flatten();
        let place = |(there, field): (&[u64; 4], &Field)| {
            let offset = there[3] as u32 as i32;
            match () {
                // Not a field of this class, so nothing else in there is to be trusted.
                () if there[2] != handle => Place::Unknown,
                () if field.is_const => Place::Constant,
                () if field.is_static && offset == -1 => Place::PerThread,
                () if offset < 0 => Place::Unknown,
                () if field.is_static => statics.map_or(Place::Unknown, |s| Place::Address(s + offset as u64)),
                // Every object begins with its class and a lock.
                () if offset as usize >= 2 * self.word => Place::Offset(offset as i64),
                () => Place::Unknown,
            }
        };
        there.as_chunks::<4>().0.iter().zip(fields).map(place).collect()
    }

    fn is_outdated(&self, memory: &dyn Memory) -> bool {
        let w = self.words(memory);
        let list = |domain: &u64| w.list(w.pointer(domain + self.layout.assemblies).unwrap_or(0));
        self.domains.iter().flat_map(list).ne(self.loaded.iter().copied())
    }

    fn compiled(&self, memory: &dyn Memory) -> Vec<Compiled> {
        let w = self.words(memory);
        let Some(table) = self.layout.jit else { return Vec::new() };
        // Where each class is in `classes`, by what Mono knows it by.
        let mut classes = HashMap::new();
        let mut first = 0;
        for (image, at) in self.images.iter().enumerate() {
            for (line, class) in self.layout.cache.all(w, *at).unwrap_or_default() {
                if self.classes.get(first + line.wrapping_sub(1)) == Some(&(image as u32, line as u32)) {
                    classes.insert(class, first + line - 1);
                }
            }
            first += self.classes[first..].partition_point(|c| c.0 as usize == image);
        }
        let entries = self.domains.iter().flat_map(|domain| table.entries(w, *domain));
        // One made for other types is not in any table, but says which class of which file it was made from.
        let made_from = |class: u64| {
            let image = w.pointer(class + self.layout.image_of?)?;
            let token = w.number(class + self.layout.cache.token, 4)?;
            let original = self.layout.cache.class(w, image, token)?;
            classes.get(&original).copied()
        };
        let compiled = |e: jit::Entry| {
            let class = classes.get(&e.class).copied().or_else(|| made_from(e.class))?;
            Some(Compiled { class, token: e.token, start: e.start, size: e.size })
        };
        entries.filter_map(compiled).collect()
    }

    fn compiled_stamp(&self, memory: &dyn Memory) -> Vec<(u64, u64, u64)> {
        let w = self.words(memory);
        let Some(table) = self.layout.jit else { return Vec::new() };
        self.domains.iter().filter_map(|domain| table.state(w, *domain)).collect()
    }

    fn methods(&self, memory: &dyn Memory, handle: u64) -> Vec<(u32, u64)> {
        const MOST: usize = 10_000;
        let w = self.words(memory);
        let Some(list) = self.layout.methods.and_then(|at| w.pointer(handle + at)) else { return Vec::new() };
        // It does not say how many there are, and what comes after is not a method of this class.
        let mut out = Vec::new();
        while out.len() < MOST
            && let Some(method) = w.pointer(w.after(list, out.len()))
            && let Some(token) = token_of(w, method, handle)
        {
            out.push((token, method));
        }
        out
    }

    fn static_data(&self, memory: &dyn Memory, handle: u64) -> Option<u64> {
        self.statics(self.words(memory), handle)
    }

    fn vtable(&self, memory: &dyn Memory, handle: u64) -> Option<u64> {
        self.table_of(self.words(memory), handle)
    }

    fn domains(&self) -> &[u64] {
        &self.domains
    }

    fn header(&self) -> usize {
        2 * self.word
    }

    fn home(&self, memory: &dyn Memory, class: usize) -> Option<Home> {
        let image = self.classes.get(class)?.0 as usize;
        (!self.is_outdated(memory)).then(|| Home { image: self.images[image], domain: self.homes[image] })
    }
}
