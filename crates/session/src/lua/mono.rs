//! The original's Mono functions, as far as tables use them.
//!
//! All is answered from the names that were read and the game's memory, so `LaunchMonoDataCollector` loads nothing.
//! Only `mono_compile_method` of a method that the game has not compiled yet needs more: the Intrusive Collector,
//! which the user attaches after its warning.
//!
//! The handles that Lua gets are numbers of our own, which no address can be, and stand for a name. Only a method is
//! the address where Mono has it, as soon as there is one: scripts look for that in Mono's own tables. Either way just
//! what was given out is known again, so nothing that a script says reaches Mono: a method to compile is asked for by
//! the number it has in its file.

use crate::ClassKey;
use crate::lua::table_script::World;
use crate::lua::write::change;
use mlua::{Function, IntoLuaMulti, Lua, Table, Value};
use scry_core::metadata::collector::Collector;
use scry_core::metadata::{CompiledCode, Framework, Metadata, Place};
use scry_core::process::Process;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Instant;

/// Where the user's collector is, if there is one.
pub(crate) type CollectorSlot = Arc<Mutex<Option<Collector>>>;

/// What the Lua knows of the game for these functions.
#[derive(Default)]
pub(crate) struct Mono {
    handles: Vec<Handle>,
    numbers: HashMap<Handle, i64>,
    /// The methods that Lua knows by their address in this game.
    placed: HashMap<i64, Handle>,
    /// Where the methods of a class are, once Mono has them.
    places: HashMap<ClassKey, HashMap<u32, u64>>,
    pub collector: Weak<Mutex<Option<Collector>>>,
    /// The user has said yes to the collector for this game.
    pub may_collect: bool,
    /// The game is stopped, so it would not answer.
    pub is_stopped: bool,
    pub compiled: Arc<CompiledCode>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Handle {
    Image(String),
    /// The class that is so many parents above this one.
    Class(ClassKey, usize),
    Method(ClassKey, u32),
}

/// Not an address: reading there gives nothing.
const FIRST: i64 = 0x7C00_0000_0000_0000;
const MOST: usize = 1 << 20;

impl Mono {
    fn number(&mut self, handle: Handle) -> mlua::Result<i64> {
        if let Some(number) = self.numbers.get(&handle) {
            return Ok(*number);
        }
        if self.handles.len() >= MOST {
            return Err(mlua::Error::runtime("too many classes and methods"));
        }
        let number = FIRST + self.handles.len() as i64;
        self.handles.push(handle.clone());
        self.numbers.insert(handle, number);
        Ok(number)
    }

    fn handle(&self, number: &Value) -> Option<Handle> {
        let number = match number {
            Value::Integer(n) => *n,
            _ => return None,
        };
        if let Some(method) = self.placed.get(&number) {
            return Some(method.clone());
        }
        self.handles.get(usize::try_from(number.checked_sub(FIRST)?).ok()?).cloned()
    }
}

/// The game and its names. None until both are there.
fn game(lua: &Lua) -> mlua::Result<Option<(Arc<Process>, Arc<Metadata>)>> {
    change(lua, |w| {
        w.on_time()?;
        let found = w.metadata.clone().filter(|m| m.framework == Framework::Mono);
        Ok(w.process.clone().zip(found))
    })
}

fn class_number(lua: &Lua, found: &Metadata, class: usize, up: usize) -> mlua::Result<i64> {
    let c = &found.classes[class];
    let assembly = found.assemblies[c.assembly].clone();
    let key = ClassKey { assembly, name: c.full_name(), generics: c.generics };
    change(lua, |w| Ok(w.mono.number(Handle::Class(key, up))))?
}

/// The class behind a handle: its place in what was read, and what the game knows it by.
fn class_of(lua: &Lua, handle: &Value) -> mlua::Result<Option<Class>> {
    let Some((process, found)) = game(lua)? else { return Ok(None) };
    let Some(Handle::Class(key, up)) = change(lua, |w| Ok(w.mono.handle(handle)))? else { return Ok(None) };
    let Some(below) = found.class(&key.assembly, &key.name, key.generics) else { return Ok(None) };
    let Some((index, pointer)) = found.level(&*process, below, up) else { return Ok(None) };
    Ok(Some(Class { process, found, below, up, index, pointer }))
}

/// Where Mono has the method, or a number of our own while it does not have it.
fn method_number(lua: &Lua, process: &Process, found: &Metadata, class: usize, token: u32) -> mlua::Result<i64> {
    let c = &found.classes[class];
    let key = ClassKey { assembly: found.assemblies[c.assembly].clone(), name: c.full_name(), generics: c.generics };
    change(lua, |w| {
        if !w.mono.places.contains_key(&key) {
            let places = found.method_places(process, class);
            if !places.is_empty() {
                w.mono.places.insert(key.clone(), places);
            }
        }
        let place = w.mono.places.get(&key).and_then(|places| places.get(&token)).copied();
        let handle = Handle::Method(key, token);
        Ok(match place {
            Some(_) if w.mono.placed.len() >= MOST => Err(mlua::Error::runtime("too many classes and methods")),
            Some(at) => {
                w.mono.placed.insert(at as i64, handle);
                Ok(at as i64)
            }
            None => w.mono.number(handle),
        })
    })?
}

struct Class {
    process: Arc<Process>,
    found: Arc<Metadata>,
    below: usize,
    up: usize,
    index: usize,
    /// None while the game has not used it.
    pointer: Option<u64>,
}

impl Class {
    /// Of this class, or the closest parent that has it.
    fn find_method(&self, lua: &Lua, name: &str) -> mlua::Result<Option<i64>> {
        let mut at = Some(self.index);
        for _ in 0..64 {
            let Some(class) = at else { break };
            if let Some(method) = self.found.classes[class].methods.iter().find(|m| m.name == name) {
                return method_number(lua, &self.process, &self.found, class, method.token).map(Some);
            }
            at = self.found.parent_class(class);
        }
        Ok(None)
    }
}

/// The names, a class in them, and a method of that.
type MethodOf = (Arc<Process>, Arc<Metadata>, usize, usize);

/// A method behind a handle.
fn method_of(lua: &Lua, handle: &Value) -> mlua::Result<Option<MethodOf>> {
    let Some((process, found)) = game(lua)? else { return Ok(None) };
    let Some(Handle::Method(key, token)) = change(lua, |w| Ok(w.mono.handle(handle)))? else { return Ok(None) };
    let Some(class) = found.class(&key.assembly, &key.name, key.generics) else { return Ok(None) };
    let Some(method) = found.classes[class].methods.iter().position(|m| m.token == token) else { return Ok(None) };
    Ok(Some((process, found, class, method)))
}

fn find_class(lua: &Lua, namespace: &str, name: &str) -> mlua::Result<Option<i64>> {
    let Some((_, found)) = game(lua)? else { return Ok(None) };
    let (name, generics) = name.split_once('`').map_or((name, 0), |(n, g)| (n, g.parse().unwrap_or(0)));
    match found.find_class(namespace, name, generics) {
        Some(Ok(class)) => class_number(lua, &found, class, 0).map(Some),
        Some(Err(e)) => Err(mlua::Error::runtime(format!("mono_findClass: {e}"))),
        None => Ok(None),
    }
}

/// The code of a method, as far as the game has made it. Looks again when it is not among what is known.
fn start_of(lua: &Lua, process: &Process, found: &Metadata, class: usize, token: u32) -> mlua::Result<Option<u64>> {
    if let Some(start) = change(lua, |w| Ok(w.mono.compiled.start(class, token)))? {
        return Ok(Some(start));
    }
    let now = Arc::new(found.compiled(process));
    let start = now.start(class, token);
    change(lua, |w| {
        w.mono.compiled = now;
        Ok(())
    })?;
    Ok(start)
}

/// 0 for one that has no code to compile, as tables expect.
fn compile(lua: &Lua, handle: Value) -> mlua::Result<i64> {
    let Some((process, found, class, method)) = method_of(lua, &handle)? else { return Ok(0) };
    if found.why_no_code(class, method).is_some() {
        return Ok(0);
    }
    let (token, name) = (found.classes[class].methods[method].token, found.classes[class].methods[method].name.clone());
    if let Some(start) = start_of(lua, &process, &found, class, token)? {
        return Ok(start as i64);
    }
    let full = format!("{}.{name}", found.classes[class].name);
    let pretend = change(lua, |w| {
        if let Some(block) = &mut w.block
            && block.is_check
        {
            return Ok(Some(block.pretend.make(0x1000, None)));
        }
        if w.block.is_some() && !w.mono.may_collect {
            return Err(format!(
                "the game has not compiled {full} yet. That needs the Intrusive Collector: attach it on the page \
                 Metadata, which asks first, then try again"
            ));
        }
        w.may_write("mono_compile_method")?;
        if w.mono.is_stopped {
            return Err("the game is stopped: let it go on first".into());
        }
        Ok(None)
    })?;
    if let Some(at) = pretend {
        return Ok(at as i64);
    }
    let slot = change(lua, |w| w.mono.collector.upgrade().ok_or_else(|| "not ready".into()))?;
    let modules = change(lua, |w| Ok(w.modules.clone()))?;
    let begun = Instant::now();
    let code = {
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(Collector::attach(process.clone(), &modules).map_err(mlua::Error::runtime)?);
        }
        let changed = "the game has loaded more code meanwhile: try again in a moment";
        let home = found.home(&*process, class).ok_or_else(|| mlua::Error::runtime(changed))?;
        let collector = slot.as_mut().ok_or_else(|| mlua::Error::runtime("not ready"))?;
        collector.compile(home, token, &name).map_err(mlua::Error::runtime)?
    };
    // Waiting for the game is not the script's time.
    change(lua, |w| {
        w.until += begun.elapsed();
        w.on_time()
    })?;
    Ok(code as i64)
}

fn list<T: mlua::IntoLua>(lua: &Lua, all: impl IntoIterator<Item = T>) -> mlua::Result<Table> {
    lua.create_sequence_from(all)
}

fn text(value: &Option<mlua::LuaString>) -> String {
    value.as_ref().map(|s| s.to_string_lossy()).unwrap_or_default()
}

pub(crate) fn setup(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    let set = |name: &str, function: mlua::Result<Function>| globals.set(name, function?);
    type Name = Option<mlua::LuaString>;

    set(
        "LaunchMonoDataCollector",
        lua.create_function(|lua, ()| {
            let is_there = game(lua)?.is_some();
            let pipe = if is_there { Value::Table(lua.create_table()?) } else { Value::Nil };
            lua.globals().set("monopipe", pipe)?;
            Ok(i64::from(is_there))
        }),
    )?;
    set(
        "mono_findClass",
        lua.create_function(|lua, (namespace, name): (Name, Name)| find_class(lua, &text(&namespace), &text(&name))),
    )?;
    set(
        "mono_findMethod",
        lua.create_function(|lua, (namespace, class, method): (Name, Name, Name)| {
            let Some(class) = find_class(lua, &text(&namespace), &text(&class))? else { return Ok(None) };
            match class_of(lua, &Value::Integer(class))? {
                Some(class) => class.find_method(lua, &text(&method)),
                None => Ok(None),
            }
        }),
    )?;
    set(
        "mono_class_findMethod",
        lua.create_function(|lua, (class, method): (Value, Name)| match class_of(lua, &class)? {
            Some(class) => class.find_method(lua, &text(&method)),
            None => Ok(None),
        }),
    )?;
    set(
        "mono_class_enumMethods",
        lua.create_function(|lua, class: Value| {
            let Some(class) = class_of(lua, &class)? else { return Ok(Value::Nil) };
            let mut all = Vec::new();
            for method in &class.found.classes[class.index].methods {
                let entry = lua.create_table()?;
                let number = method_number(lua, &class.process, &class.found, class.index, method.token)?;
                entry.set("method", number)?;
                entry.set("name", method.name.as_str())?;
                all.push(entry);
            }
            list(lua, all).map(Value::Table)
        }),
    )?;
    set(
        "mono_class_enumFields",
        lua.create_function(|lua, class: Value| {
            let Some(class) = class_of(lua, &class)? else { return Ok(Value::Nil) };
            let levels = class.found.look(&*class.process, class.below);
            let Some(level) = levels.get(class.up) else { return Ok(Value::Nil) };
            let data = class.pointer.and_then(|at| class.found.static_data(&*class.process, at));
            let mut all = Vec::new();
            for member in &level.fields {
                let entry = lua.create_table()?;
                entry.set("name", member.field.name.as_str())?;
                entry.set("typename", member.kind.text.as_str())?;
                entry.set("isStatic", member.field.is_static)?;
                entry.set("isConst", member.field.is_const)?;
                match member.place {
                    Place::Offset(offset) => entry.set("offset", offset)?,
                    Place::Address(at) => {
                        entry.set("staticAddress", at as i64)?;
                        entry.set("offset", data.and_then(|data| at.checked_sub(data)).map(|o| o as i64))?;
                    }
                    _ => {}
                }
                all.push(entry);
            }
            list(lua, all).map(Value::Table)
        }),
    )?;
    set(
        "mono_class_getParent",
        lua.create_function(|lua, class: Value| {
            let Some(class) = class_of(lua, &class)? else { return Ok(None) };
            let Some(parent) = class.found.parent_class(class.index) else { return Ok(None) };
            // A generic one is another for each type, so it keeps the way there.
            let (from, up) = match class.found.classes[parent].generics {
                0 => (parent, 0),
                _ => (class.below, class.up + 1),
            };
            class_number(lua, &class.found, from, up).map(Some)
        }),
    )?;
    set(
        "mono_class_getFullName",
        lua.create_function(|lua, class: Value| {
            Ok(class_of(lua, &class)?.map(|class| {
                let c = &class.found.classes[class.index];
                let dot = if c.namespace.is_empty() { "" } else { "." };
                format!("{}{dot}{}", c.namespace, c.name.replace('.', "+"))
            }))
        }),
    )?;
    // The domain may come first. Each class is looked at where the game runs it.
    set(
        "mono_class_getStaticFieldAddress",
        lua.create_function(|lua, (first, second): (Value, Value)| {
            let class = class_of(lua, if second.is_nil() { &first } else { &second })?;
            let data = class.and_then(|c| c.found.static_data(&*c.process, c.pointer?));
            Ok(data.map(|at| at as i64))
        }),
    )?;
    set(
        "mono_class_getVTable",
        lua.create_function(|lua, (first, second): (Value, Value)| {
            let class = class_of(lua, if second.is_nil() { &first } else { &second })?;
            let table = class.and_then(|c| c.found.vtable(&*c.process, c.pointer?));
            Ok(table.map(|at| at as i64))
        }),
    )?;
    set(
        "mono_method_getSignature",
        lua.create_function(|lua, method: Value| {
            let Some((_, found, class, method)) = method_of(lua, &method)? else { return ().into_lua_multi(lua) };
            let method = &found.classes[class].methods[method];
            let names = list(lua, method.args.iter().map(|arg| arg.1.as_str()))?;
            (method.signature.0.as_str(), names, method.signature.1.as_str()).into_lua_multi(lua)
        }),
    )?;
    set("mono_compile_method", lua.create_function(compile))?;
    set(
        "mono_getJitInfo",
        lua.create_function(|lua, at: Value| {
            let Some((process, found)) = game(lua)? else { return Ok(Value::Nil) };
            let Some(at) = change(lua, |w| Ok(w.place(&at)))? else { return Ok(Value::Nil) };
            let mut known = change(lua, |w| Ok(w.mono.compiled.clone()))?;
            if known.at(at).is_none() {
                known = Arc::new(found.compiled(&*process));
                change(lua, |w| {
                    w.mono.compiled = known.clone();
                    Ok(())
                })?;
            }
            let Some(one) = known.at(at).copied() else { return Ok(Value::Nil) };
            let info = lua.create_table()?;
            info.set("method", method_number(lua, &process, &found, one.class, one.token)?)?;
            info.set("code_start", one.start as i64)?;
            info.set("code_size", one.size as i64)?;
            Ok(Value::Table(info))
        }),
    )?;
    set(
        "mono_enumDomains",
        lua.create_function(|lua, ()| {
            let Some((_, found)) = game(lua)? else { return Ok(None) };
            list(lua, found.domains().iter().map(|at| *at as i64)).map(Some)
        }),
    )?;
    // An assembly and its image are one here.
    set(
        "mono_enumAssemblies",
        lua.create_function(|lua, ()| {
            let Some((_, found)) = game(lua)? else { return Ok(None) };
            let images = images(lua, &found)?;
            list(lua, images).map(Some)
        }),
    )?;
    set(
        "mono_getImageFromAssembly",
        lua.create_function(|lua, assembly: Value| {
            let handle = change(lua, |w| Ok(w.mono.handle(&assembly)))?;
            Ok(matches!(handle, Some(Handle::Image(_))).then_some(assembly))
        }),
    )?;
    set(
        "mono_enumImages",
        lua.create_function(|lua, each: Option<Function>| {
            let Some((_, found)) = game(lua)? else { return Ok(None) };
            let images = images(lua, &found)?;
            if let Some(each) = each {
                for image in &images {
                    each.call::<()>(*image)?;
                }
            }
            list(lua, images).map(Some)
        }),
    )?;
    set(
        "mono_image_get_name",
        lua.create_function(|lua, image: Value| {
            Ok(match change(lua, |w| Ok(w.mono.handle(&image)))? {
                Some(Handle::Image(name)) => Some(name),
                _ => None,
            })
        }),
    )?;
    set(
        "mono_image_enumClasses",
        lua.create_function(|lua, image: Value| {
            let Some((_, found)) = game(lua)? else { return Ok(None) };
            let Some(Handle::Image(name)) = change(lua, |w| Ok(w.mono.handle(&image)))? else { return Ok(None) };
            let mut all = Vec::new();
            for (i, class) in found.classes.iter().enumerate() {
                if found.assemblies[class.assembly] != name {
                    continue;
                }
                change(lua, |w| w.on_time())?;
                let entry = lua.create_table()?;
                entry.set("class", class_number(lua, &found, i, 0)?)?;
                entry.set("classname", class.name.replace('.', "+"))?;
                entry.set("namespace", class.namespace.as_str())?;
                all.push(entry);
            }
            list(lua, all).map(Some)
        }),
    )?;
    Ok(())
}

fn images(lua: &Lua, found: &Metadata) -> mlua::Result<Vec<i64>> {
    let number = |name: &String| change(lua, |w| Ok(w.mono.number(Handle::Image(name.clone()))))?;
    found.assemblies.iter().map(number).collect()
}

impl World {
    /// Another game has other names, and other code.
    pub(crate) fn forget_mono(&mut self) {
        self.mono.compiled = Default::default();
        self.mono.placed.clear();
        self.mono.places.clear();
    }
}
