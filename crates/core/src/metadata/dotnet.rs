//! .NET, Core and Framework.
//!
//! The names come from the files in the program's memory, as for Mono. Where things are while it runs is asked of
//! Microsoft's own reader, which knows every version of its runtime: see `crates/inspector`. Nothing goes into the
//! program, and nothing runs there.

use super::assembly::{Assembly, read_metadata};
use super::inspector::Inspector;
use super::{Compiled, Fail, Field, Framework, Home, Metadata, Place, Reader};
use crate::Memory;
use crate::process::{Module, Process};
use crate::scan::Progress;
use scry_inspector::{Answer, Class, Request};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub fn module(modules: &[Module]) -> Option<&Module> {
    let is_runtime = |name: &str| ["coreclr.dll", "clr.dll", "mscorwks.dll"].contains(&name);
    modules.iter().find(|m| is_runtime(&m.name.to_lowercase()))
}

/// A class that the program does not use yet is looked for again after this, and what is said about one is kept so long.
const AGAIN: Duration = Duration::from_secs(1);
/// So many methods are asked about at once, so that other questions get in between.
const AT_ONCE: usize = 256;

#[derive(Default)]
struct Types {
    /// The method table of each line of a module's classes.
    tables: HashMap<u32, u64>,
    read: Option<Instant>,
}

struct DotNet {
    inspector: Inspector,
    pointer_size: usize,
    domains: Vec<u64>,
    /// Every module of every domain.
    loaded: Vec<u64>,
    /// Those with a file.
    images: Vec<u64>,
    /// The image and line of each class.
    classes: Vec<(u32, u32)>,
    /// The line of each class's first field in its file.
    first_fields: Vec<u32>,
    /// The numbers of each class's methods.
    methods: Vec<Vec<u32>>,
    /// By image.
    types: Mutex<Vec<Types>>,
    /// What was last said about each method table, and when.
    said: Mutex<HashMap<u64, (Instant, Arc<Class>)>>,
}

fn loaded(inspector: &Inspector) -> Result<(Vec<u64>, Vec<scry_inspector::Module>), String> {
    match inspector.ask(&Request::Loaded)? {
        Answer::Loaded { domains, modules } => Ok((domains, modules)),
        _ => Err("the inspector answered something else".into()),
    }
}

pub fn read(process: &Process, modules: &[Module], progress: &Progress) -> Result<Metadata, Fail> {
    let runtime = module(modules).ok_or_else(|| Fail::Unknown(".NET itself".into()))?;
    let open = Request::Open {
        pid: process.pid,
        runtime: runtime.path.clone(),
        modules: modules.iter().map(|m| (m.name.clone(), m.base)).collect(),
    };
    let inspector = Inspector::start(process.is_64, open).map_err(Fail::Unknown)?;
    // A runtime that has only just started has nothing to say yet.
    let (domains, all) = match loaded(&inspector) {
        Ok(found) => found,
        Err(_) => return Err(inspector.trouble().map_or(Fail::NotYet, Fail::Unknown)),
    };
    let (mut images, mut assemblies) = (Vec::new(), Vec::new());
    let (mut classes, mut first_fields, mut methods) = (Vec::new(), Vec::new(), Vec::new());
    for found in &all {
        if progress.cancel.load(Relaxed) {
            return Err(Fail::Cancelled);
        }
        if found.image == 0 || found.made_up {
            continue;
        }
        let Some((raw, places)) = read_metadata(process, found.image) else { continue };
        let Some(assembly) = Assembly::parse(&raw, &|rva| places.code(process, rva)) else { continue };
        let index = images.len() as u32;
        for (line, class) in assembly.classes.iter().enumerate() {
            classes.push((index, line as u32 + 1));
            first_fields.push(class.first_field);
            methods.push(class.methods.iter().map(|m| m.token).collect());
        }
        images.push(found.address);
        assemblies.push(assembly);
    }
    if assemblies.is_empty() {
        return Err(Fail::NotYet);
    }
    let reader = DotNet {
        inspector,
        pointer_size: process.pointer_size(),
        domains,
        loaded: all.iter().map(|m| m.address).collect(),
        types: Mutex::new(images.iter().map(|_| Types::default()).collect()),
        said: Mutex::default(),
        images,
        classes,
        first_fields,
        methods,
    };
    Ok(Metadata::new(Framework::DotNet, assemblies, Box::new(reader)))
}

impl DotNet {
    /// The line and method table of each class of a module that the program uses.
    fn used(&self, image: usize) -> Vec<(u32, u64)> {
        match self.inspector.ask(&Request::Classes { module: self.images[image] }) {
            Ok(Answer::Classes(classes)) => classes,
            _ => Vec::new(),
        }
    }

    /// Every entry of a table asks again and again, so what was said a moment ago is said again.
    fn class(&self, table: u64) -> Option<Arc<Class>> {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, class)) = said.get(&table).filter(|(at, _)| at.elapsed() < AGAIN) {
            return Some(class.clone());
        }
        match self.inspector.ask(&Request::Class { table }) {
            Ok(Answer::Class(class)) => {
                let class = Arc::new(class);
                said.insert(table, (Instant::now(), class.clone()));
                Some(class)
            }
            _ => None,
        }
    }
}

impl Reader for DotNet {
    fn handle(&self, _: &dyn Memory, class: usize) -> Option<u64> {
        let (image, line) = *self.classes.get(class)?;
        let mut types = self.types.lock().unwrap_or_else(PoisonError::into_inner);
        let types = &mut types[image as usize];
        let is_old = types.read.is_none_or(|at| at.elapsed() >= AGAIN);
        if !types.tables.contains_key(&line) && is_old {
            types.tables = self.used(image as usize).into_iter().collect();
            // Nothing at all is what a program gives that cannot be read, which says nothing about later.
            types.read = (!types.tables.is_empty()).then(Instant::now);
        }
        types.tables.get(&line).copied()
    }

    fn parent(&self, _: &dyn Memory, handle: u64) -> Option<u64> {
        self.class(handle).map(|class| class.parent).filter(|parent| *parent != 0)
    }

    fn places(&self, _: &dyn Memory, handle: u64, fields: &[Field]) -> Vec<Place> {
        let Some(there) = self.class(handle) else { return Vec::new() };
        // The class of this table, to know where its fields begin in the file.
        let class = self
            .images
            .iter()
            .position(|m| *m == there.module)
            .and_then(|image| self.classes.binary_search(&(image as u32, there.line)).ok());
        let Some(first) = class.map(|class| self.first_fields[class]) else { return Vec::new() };
        let found: HashMap<u32, &scry_inspector::Field> = there.fields.iter().map(|f| (f.line, f)).collect();
        let place = |(i, field): (usize, &Field)| {
            if field.is_const {
                return Place::Constant;
            }
            let Some(there_field) = found.get(&(first + i as u32)) else { return Place::Unknown };
            if there_field.per_thread {
                Place::PerThread
            } else if there_field.is_static {
                // Numbers and pointers are apart from what the collector of garbage has to look at.
                let is_plain = matches!(there_field.element, 0x02..=0x0d | 0x0f | 0x18 | 0x19 | 0x1b);
                let base = if is_plain { there.statics.0 } else { there.statics.1 };
                if base == 0 { Place::Unknown } else { Place::Address(base + there_field.offset) }
            } else {
                // Counted from after what every object begins with.
                Place::Offset((there_field.offset + self.pointer_size as u64) as i64)
            }
        };
        fields.iter().enumerate().map(place).collect()
    }

    fn is_outdated(&self, _: &dyn Memory) -> bool {
        loaded(&self.inspector).is_ok_and(|(_, now)| !now.iter().map(|m| m.address).eq(self.loaded.iter().copied()))
    }

    fn home(&self, _: &dyn Memory, _: usize) -> Option<Home> {
        // Only for the collector, which is Mono's.
        None
    }

    fn compiled_stamp(&self, _: &dyn Memory) -> Vec<(u64, u64, u64)> {
        match self.inspector.ask(&Request::CodeStamp) {
            Ok(Answer::CodeStamp(stamp)) => stamp,
            _ => Vec::new(),
        }
    }

    fn compiled(&self, _: &dyn Memory) -> Vec<Compiled> {
        let mut out = Vec::new();
        for (image, module) in self.images.iter().enumerate() {
            let mut wanted: Vec<(usize, u32)> = Vec::new();
            for (line, _) in self.used(image) {
                let Ok(class) = self.classes.binary_search(&(image as u32, line)) else { continue };
                wanted.extend(self.methods[class].iter().map(|token| (class, *token)));
            }
            for some in wanted.chunks(AT_ONCE) {
                let tokens = some.iter().map(|(_, token)| *token).collect();
                let Ok(Answer::Code(code)) = self.inspector.ask(&Request::Code { module: *module, tokens }) else {
                    return out;
                };
                let found = some.iter().zip(code).filter_map(|(&(class, token), code)| {
                    let (start, size) = code?;
                    Some(Compiled { class, token, start, size })
                });
                out.extend(found);
            }
        }
        out
    }

    fn static_data(&self, _: &dyn Memory, handle: u64) -> Option<u64> {
        self.class(handle).map(|class| class.statics.0).filter(|at| *at != 0)
    }

    fn vtable(&self, _: &dyn Memory, handle: u64) -> Option<u64> {
        // Every object begins with its method table.
        Some(handle)
    }

    fn domains(&self) -> &[u64] {
        &self.domains
    }

    fn header(&self) -> usize {
        self.pointer_size
    }

    fn trouble(&self) -> Option<String> {
        self.inspector.trouble()
    }

    fn helper(&self) -> Option<u32> {
        self.inspector.pid()
    }

    fn close(&self) {
        self.inspector.close();
    }
}
