//! The names that a game was built with: its classes and their fields, with where those are in memory now.
//!
//! What each framework has to tell is behind [`Reader`]; the rest is the same for all. Everything is read from
//! outside: nothing is run, loaded or written in the game. What is read may be anything, so every count, length and
//! list has a limit.

pub mod assembly;
mod code;
pub mod collector;
mod compiled;
mod dotnet;
mod getter;
mod handles;
mod inspector;
pub mod mono;
mod texts;

use crate::Memory;
use crate::process::{Module, Process};
use crate::scan::Progress;
use crate::value::Number;
use std::collections::HashMap;

pub use code::How;
pub use compiled::{Compiled, CompiledCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
    Mono,
    Il2Cpp,
    DotNet,
}

/// Whether the game is made with Unity.
pub fn is_unity(modules: &[Module]) -> bool {
    // Older ones are one program, with Mono in a folder of its own.
    modules
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case("UnityPlayer.dll") || m.path.to_lowercase().contains(r"_data\mono\"))
}

impl Framework {
    /// What the game was built with, from the modules it has loaded.
    pub fn of(modules: &[Module]) -> Option<Framework> {
        let has = |wanted: &dyn Fn(&str) -> bool| modules.iter().any(|m| wanted(&m.name.to_lowercase()));
        if mono::module(modules).is_some() {
            Some(Framework::Mono)
        } else if has(&|name| name == "gameassembly.dll") {
            Some(Framework::Il2Cpp)
        } else if has(&|name| ["coreclr.dll", "clr.dll", "mscorwks.dll"].contains(&name)) {
            Some(Framework::DotNet)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Framework::Mono => "Mono",
            Framework::Il2Cpp => "IL2CPP",
            Framework::DotNet => ".NET",
        }
    }

    /// Whether there is a [`Reader`] for it.
    pub fn is_readable(self) -> bool {
        matches!(self, Framework::Mono | Framework::DotNet)
    }

    /// Whether Scry can have it compile a method, with the collector.
    pub fn compiles(self) -> bool {
        self == Framework::Mono
    }
}

/// Why nothing was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The game has not come far enough yet.
    NotYet,
    Cancelled,
    /// It is not built as we know it. What was looked for and not found.
    Unknown(String),
}

/// Gets at what is known only while the game runs. A `handle` is what the framework itself knows a class by.
pub trait Reader: Send + Sync {
    /// The class at this place in `Metadata::classes`. None while the game has not used it yet.
    fn handle(&self, memory: &dyn Memory, class: usize) -> Option<u64>;

    /// The class it is made from: for `Manager : Singleton<Manager>` that `Singleton` which is only for managers.
    fn parent(&self, memory: &dyn Memory, handle: u64) -> Option<u64>;

    /// Where each of its own fields is.
    fn places(&self, memory: &dyn Memory, handle: u64, fields: &[Field]) -> Vec<Place>;

    /// Whether the game has loaded more code since.
    fn is_outdated(&self, memory: &dyn Memory) -> bool;

    /// Where the runtime itself has the file of this class. None when the game has loaded more or less since it was
    /// read, as what was found then may be gone.
    fn home(&self, memory: &dyn Memory, class: usize) -> Option<Home>;

    /// The methods that the game has compiled so far. Nothing is compiled by asking.
    fn compiled(&self, memory: &dyn Memory) -> Vec<Compiled>;

    /// Changes when `compiled` would say something else.
    fn compiled_stamp(&self, memory: &dyn Memory) -> Vec<(u64, u64, u64)>;

    /// What the runtime knows each method of a class by, with its number in the file. Empty until it needs them.
    fn methods(&self, _memory: &dyn Memory, _handle: u64) -> Vec<(u32, u64)> {
        Vec::new()
    }

    fn static_data(&self, memory: &dyn Memory, handle: u64) -> Option<u64>;

    fn vtable(&self, memory: &dyn Memory, handle: u64) -> Option<u64>;

    fn domains(&self) -> &[u64];

    /// How much every object begins with, in bytes.
    fn header(&self) -> usize;

    /// Why nothing can be asked any more, if something went wrong.
    fn trouble(&self) -> Option<String> {
        None
    }

    /// The process that is asked for it, if it takes one.
    fn helper(&self) -> Option<u32> {
        None
    }

    /// Ends what runs for it.
    fn close(&self) {}
}

/// The file of a class, as the runtime knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Home {
    pub image: u64,
    /// The part of the game that the file is loaded in.
    pub domain: u64,
}

/// Where a field is right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// So far into every object of the class.
    Offset(i64),
    /// Of a static field.
    Address(u64),
    /// Part of the code, so nowhere.
    Constant,
    /// Each thread has its own.
    PerThread,
    /// The game has not made it yet, or it could not be read.
    Unknown,
}

pub struct Metadata {
    pub framework: Framework,
    /// The files that the classes are from.
    pub assemblies: Vec<String>,
    pub classes: Vec<Class>,
    /// By lower case name, also without namespace.
    names: HashMap<String, Vec<u32>>,
    reader: Box<dyn Reader>,
    users: Users,
}

pub struct Class {
    pub assembly: usize,
    pub namespace: String,
    /// With the classes around it: `Player.Stats`.
    pub name: String,
    pub parent: Option<Type>,
    pub kind: ClassKind,
    /// Only its own, not those of its parent.
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub properties: Vec<Property>,
    pub interfaces: Vec<Type>,
    /// How many types it has to be given, as `List<T>` one.
    pub generics: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Struct,
    Enum,
    Interface,
    Delegate,
}

impl ClassKind {
    pub fn name(self) -> &'static str {
        match self {
            ClassKind::Class => "Class",
            ClassKind::Struct => "Struct",
            ClassKind::Enum => "Enum",
            ClassKind::Interface => "Interface",
            ClassKind::Delegate => "Delegate",
        }
    }
}

impl Class {
    pub fn full_name(&self) -> String {
        if self.namespace.is_empty() { self.name.clone() } else { format!("{}.{}", self.namespace, self.name) }
    }

    /// `<,>` for a class made for two other types, as C# writes it.
    pub fn suffix(&self) -> String {
        if self.generics == 0 { String::new() } else { format!("<{}>", ",".repeat(self.generics.min(8) - 1)) }
    }
}

pub struct Field {
    /// As the code has it: a property that the compiler made a field for has the property's name.
    pub name: String,
    pub kind: Type,
    pub is_static: bool,
    pub is_const: bool,
    /// What a constant is, as text.
    pub value: Option<String>,
}

pub struct Method {
    pub name: String,
    pub token: u32,
    /// See `assembly::RawMethod`.
    pub has_code: bool,
    pub is_static: bool,
    pub returns: Type,
    pub args: Vec<(Type, String)>,
    /// The types of those, and what it returns, as Mono writes them: `int,string` and `void`.
    pub signature: (String, String),
    pub uses: Vec<Use>,
}

pub struct Property {
    pub name: String,
    pub kind: Type,
    pub is_static: bool,
    pub gets: bool,
    pub sets: bool,
    pub uses: Vec<Use>,
}

/// Something that the code of a method or property names.
pub struct Use {
    pub how: How,
    /// The class that has it. None for a text, or when it is not in the files that were read.
    pub class: Option<usize>,
    /// The name of the member, or the text.
    pub name: String,
}

/// By class and name: the classes whose code uses that member, and what of them does how.
type Users = HashMap<(usize, String), Vec<(usize, User, How)>>;

/// Whose code uses something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum User {
    Method(usize),
    Property(usize),
}

/// What a field holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    /// As one would write it: `List<int>`.
    pub text: String,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Number(Number),
    /// A pointer to a text object.
    Text,
    /// A pointer to an object, with its class if that is known. `with`: what a generic one was given.
    Object {
        class: Option<usize>,
        with: Vec<Type>,
    },
    /// The fields themselves, without a pointer.
    Struct {
        class: Option<usize>,
        with: Vec<Type>,
    },
    /// A pointer to an array.
    Array(Box<Type>),
    Pointer,
    /// What the class was given for this one of its types.
    Var(usize),
    Unknown,
}

impl Type {
    /// With the types that its class was given.
    fn given(&self, with: &[Type]) -> Type {
        match self.shape {
            Shape::Var(i) => with.get(i).cloned().unwrap_or_else(|| self.clone()),
            _ => self.clone(),
        }
    }
}

/// A class or one of those it is made from, as it is in the game now.
pub struct Level<'a> {
    pub class: &'a Class,
    /// None while the game has not used it.
    pub handle: Option<u64>,
    pub fields: Vec<Member<'a>>,
}

pub struct Member<'a> {
    pub field: &'a Field,
    pub kind: Type,
    pub place: Place,
}

/// A number, text or pointer in every object of a class, as `Metadata::plain_fields` finds them.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainField {
    pub offset: i64,
    pub name: String,
    pub holds: Holds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Number(Number),
    /// With the class of what it leads to, if that is known.
    Pointer(Option<usize>),
    /// A struct whose parts are not known.
    Bytes,
}

/// Longer lines of parents are a mistake.
const MOST_PARENTS: usize = 64;
/// How deep structs inside structs are looked into.
const MOST_NESTED: usize = 4;
const MOST_PLAIN: usize = 2000;

/// Reads the names of a game that was built with something we know.
pub fn read(process: &Process, modules: &[Module], progress: &Progress) -> Result<Metadata, Fail> {
    match Framework::of(modules) {
        Some(Framework::Mono) => mono::read(process, modules, process.pointer_size(), progress),
        Some(Framework::DotNet) => dotnet::read(process, modules, progress),
        _ => Err(Fail::Unknown("a framework that can be read".into())),
    }
}

impl Metadata {
    fn new(framework: Framework, assemblies: Vec<assembly::Assembly>, reader: Box<dyn Reader>) -> Metadata {
        let (assemblies, classes) = build(assemblies);
        let mut names: HashMap<String, Vec<u32>> = HashMap::new();
        for (i, class) in classes.iter().enumerate() {
            let full = class.full_name().to_lowercase();
            let short = class.name.to_lowercase();
            if short != full {
                names.entry(short).or_default().push(i as u32);
            }
            names.entry(full).or_default().push(i as u32);
        }
        let users = users(&classes);
        Metadata { framework, assemblies, classes, names, reader, users }
    }

    /// Whose code uses this member of a class: the class, what of it, and how.
    pub fn users(&self, class: usize, name: &str) -> &[(usize, User, How)] {
        self.users.get(&(class, name.to_string())).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn is_outdated(&self, memory: &dyn Memory) -> bool {
        self.reader.is_outdated(memory)
    }

    /// Why nothing about where things are can be asked any more, if something went wrong.
    pub fn trouble(&self) -> Option<String> {
        self.reader.trouble()
    }

    /// The process beside Scry that is asked, if there is one.
    pub fn helper(&self) -> Option<u32> {
        self.reader.helper()
    }

    /// Ends what runs for it, also while others still hold on to the names.
    pub fn close(&self) {
        self.reader.close();
    }

    /// Why this method of a class cannot be compiled, if it cannot.
    pub fn why_no_code(&self, class: usize, method: usize) -> Option<&'static str> {
        let class = self.classes.get(class)?;
        if class.generics > 0 {
            Some("Its class is made for other types: there is code for each of those, not for this one")
        } else if !class.methods.get(method)?.has_code {
            Some("It has no code of its own to compile: it is abstract, native or made for other types")
        } else if !self.framework.compiles() {
            Some("It has code once the game has run it: Scry cannot have this runtime compile it")
        } else {
            None
        }
    }

    pub fn home(&self, memory: &dyn Memory, class: usize) -> Option<Home> {
        self.reader.home(memory, class)
    }

    pub fn compiled(&self, memory: &dyn Memory) -> CompiledCode {
        CompiledCode::new(self.reader.compiled(memory))
    }

    /// Where the runtime keeps each method of a class, by its number. Empty while it has not needed them.
    pub fn method_places(&self, memory: &dyn Memory, class: usize) -> HashMap<u32, u64> {
        let handle = self.reader.handle(memory, class);
        handle.map(|handle| self.reader.methods(memory, handle).into_iter().collect()).unwrap_or_default()
    }

    pub fn compiled_stamp(&self, memory: &dyn Memory) -> Vec<(u64, u64, u64)> {
        self.reader.compiled_stamp(memory)
    }

    /// `Player:Update`. None for one that is not in what was read.
    pub fn method_name(&self, class: usize, token: u32) -> Option<String> {
        let class = self.classes.get(class)?;
        let method = class.methods.iter().find(|m| m.token == token)?;
        Some(format!("{}:{}", class.name, method.name))
    }

    /// Methods, with their class, whose name has this text in it: `Class:method` looks for both.
    pub fn search_methods(&self, text: &str) -> Vec<(usize, usize)> {
        let text = text.trim().to_lowercase();
        let (outer, wanted) = text.rsplit_once([':', '.']).unwrap_or(("", &text));
        if wanted.is_empty() {
            return Vec::new();
        }
        let is_library: Vec<bool> = self.assemblies.iter().map(|name| is_library(name)).collect();
        let mut found = Vec::new();
        for (i, class) in self.classes.iter().enumerate() {
            if !class.full_name().to_lowercase().contains(outer) {
                continue;
            }
            for (n, method) in class.methods.iter().enumerate() {
                let name = method.name.to_lowercase();
                // What the compiler named is in nobody's way here.
                if let Some(at) = name.find(wanted).filter(|_| !name.contains('<')) {
                    let fits = if at > 0 { 2 } else { usize::from(name.len() > wanted.len()) };
                    let order = (fits, is_library[class.assembly], &*method.name, &*class.name);
                    found.push((order, (i, n)));
                }
            }
        }
        found.sort();
        found.into_iter().map(|(_, place)| place).collect()
    }

    /// Where the code of `Class:Method` starts, also when a parent of the class has it. Of several methods of one name
    /// it is the first that the class declares. None: no such name here. An error says why there is no address.
    pub fn find_method(&self, code: &CompiledCode, name: &str) -> Option<Result<u64, String>> {
        let (class, method) = name.rsplit_once(':')?;
        let has = |c: &Class, same_case: bool| c.methods.iter().position(|m| is_named(m, method, same_case));
        let (class, owner, same_case) =
            match self.pick(class.trim_end_matches(':'), name, &|c, same| has(c, same).is_some())? {
                Ok(found) => found,
                Err(e) => return Some(Err(e)),
            };
        let mut up = class;
        for _ in 0..owner {
            up = match self.classes[up].parent.as_ref()?.shape {
                Shape::Object { class: Some(up), .. } => up,
                _ => return None,
            };
        }
        let index = has(&self.classes[up], same_case)?;
        let token = self.classes[up].methods[index].token;
        Some(code.start(up, token).ok_or_else(|| match (self.trouble(), self.why_no_code(up, index)) {
            (Some(trouble), _) => format!("'{name}' has no address: {trouble}"),
            (None, Some(why)) if self.framework.compiles() => format!("'{name}' has no address. {why}"),
            (None, Some(_)) => format!("'{name}' is not compiled yet: the game has not run it"),
            (None, None) => {
                format!("'{name}' is not compiled yet: the game has not run it. Metadata can have it compiled")
            }
        }))
    }

    /// Classes, or fields with their class, whose name has this text in it, whatever the case: `Class.field` looks for
    /// both. The best matches come first, then what is the game's own, then by name.
    pub fn search(&self, text: &str, fields: bool) -> Vec<(usize, Option<usize>)> {
        let text = text.trim().to_lowercase();
        // The lower, the better it fits.
        let fit = |name: &str, text: &str| {
            let name = name.to_lowercase();
            name.find(text).map(|at| if at > 0 { 2 } else { usize::from(name.len() > text.len()) })
        };
        let is_library: Vec<bool> = self.assemblies.iter().map(|name| is_library(name)).collect();
        let mut found = Vec::new();
        for (i, class) in self.classes.iter().enumerate() {
            // What only the compiler gave a name comes after what has a real one.
            let rest = (is_library[class.assembly], class.name.contains('<'));
            if !fields {
                let full = || fit(&class.full_name(), &text).filter(|_| text.contains('.'));
                found.extend(
                    fit(&class.name, &text).or_else(full).map(|fits| ((fits, rest, &*class.name, ""), (i, None))),
                );
                continue;
            }
            let (outer, wanted) = text.rsplit_once('.').unwrap_or(("", &text));
            if fit(&class.full_name(), outer).is_none() {
                continue;
            }
            let fits = |(n, f): (usize, &'_ Field)| fit(&f.name, wanted).map(|fits| (fits, n));
            let all = class.fields.iter().enumerate().filter_map(fits);
            found.extend(all.map(|(fits, n)| ((fits, rest, &*class.fields[n].name, &*class.name), (i, Some(n)))));
        }
        found.sort();
        found.into_iter().map(|(_, place)| place).collect()
    }

    /// What the class is made from, the closest first, with its place in `classes` when it was read.
    pub fn parents(&self, class: usize) -> Vec<(String, Option<usize>)> {
        let (mut out, mut at) = (Vec::new(), class);
        while let Some(parent) = self.classes[at].parent.as_ref().filter(|_| out.len() < MOST_PARENTS) {
            let Shape::Object { class, .. } = parent.shape else { break };
            out.push((parent.text.clone(), class));
            let Some(class) = class else { break };
            at = class;
        }
        out
    }

    /// What to type to get to a static field of this class, or of its parents: with the namespace only when it could
    /// be another one without. None when no name leads there.
    pub fn address_text(&self, memory: &dyn Memory, class: usize, field: &str, at: u64) -> Option<String> {
        let class = &self.classes[class];
        let names = [format!("{}.{field}", class.name), format!("{}.{field}", class.full_name())];
        let name = names.into_iter().find(|name| self.find(memory, name) == Some(Ok(at)))?;
        // Other signs would mean something in an address.
        if name.chars().all(crate::address::is_name) {
            Some(name)
        } else {
            (!name.contains('"')).then(|| format!("\"{name}\""))
        }
    }

    /// The class of this file and name, made for this many other types: `Action` and `Action<>` are two classes.
    pub fn class(&self, assembly: &str, full_name: &str, generics: usize) -> Option<usize> {
        let same = |i: &usize| {
            let class = &self.classes[*i];
            let is_same = class.generics == generics && class.full_name() == full_name;
            is_same && self.assemblies[class.assembly] == assembly
        };
        self.names.get(&full_name.to_lowercase())?.iter().map(|i| *i as usize).find(same)
    }

    /// The class and those it is made from, itself first, with all fields and where they are now.
    pub fn look(&self, memory: &dyn Memory, class: usize) -> Vec<Level<'_>> {
        let mut out = Vec::new();
        self.each_level(memory, class, |index, handle, with| {
            let class = &self.classes[index];
            let places = match handle {
                Some(handle) => self.reader.places(memory, handle, &class.fields),
                None => Vec::new(),
            };
            let place = |i: usize, field: &Field| match places.get(i) {
                _ if field.is_const => Place::Constant,
                Some(place) => *place,
                None => Place::Unknown,
            };
            let member =
                |(i, field): (usize, _)| Member { field, kind: field.kind.given(with), place: place(i, field) };
            let fields = class.fields.iter().enumerate().map(member).collect();
            out.push(Level { class, handle, fields });
            true
        });
        out
    }

    /// Goes on for as long as `each` says so. It gets the class, its handle and the types it was given.
    fn each_level(&self, memory: &dyn Memory, class: usize, mut each: impl FnMut(usize, Option<u64>, &[Type]) -> bool) {
        let (mut class, mut with) = (class, Vec::new());
        // One that is generic itself has a handle too, but nothing of it is anywhere.
        let mut handle = self.reader.handle(memory, class).filter(|_| self.classes[class].generics == 0);
        for _ in 0..MOST_PARENTS {
            if !each(class, handle, &with) {
                return;
            }
            let Some(parent) = &self.classes[class].parent else { return };
            let Shape::Object { class: Some(next), with: given } = &parent.shape else { return };
            with = given.iter().map(|kind| kind.given(&with)).collect();
            handle = handle.and_then(|handle| self.reader.parent(memory, handle));
            class = *next;
        }
    }

    /// Where a static field is: `Class.field`, with or without the namespace, also when a parent of the class has
    /// it. Upper and lower case only count where it matters. None: no such name here. An error says why it is known,
    /// but has no address.
    pub fn find(&self, memory: &dyn Memory, name: &str) -> Option<Result<u64, String>> {
        let (class, field) = name.rsplit_once(['.', ':'])?;
        let has = |c: &Class, same_case: bool| c.fields.iter().any(|f| is_static(f, field, same_case));
        Some(match self.pick(class, name, &has)? {
            Ok((class, owner, same_case)) => self.static_address(memory, class, owner, field, same_case, name),
            Err(e) => Err(e),
        })
    }

    /// The class that `text` means and that `has` what is asked for, itself or in a parent: the class, how many parents
    /// up it is, and whether upper and lower case counted.
    #[allow(clippy::type_complexity)]
    fn pick(
        &self,
        text: &str,
        name: &str,
        has: &dyn Fn(&Class, bool) -> bool,
    ) -> Option<Result<(usize, usize, bool), String>> {
        let class = text.replace([':', '+', '/'], ".");
        let there: Vec<usize> = self.names.get(&class.to_lowercase())?.iter().map(|i| *i as usize).collect();
        // The better the name fits, the sooner it is taken. Within one step it has to be the only one.
        let is_exact = |i: &usize| self.classes[*i].name == class || self.classes[*i].full_name() == class;
        for same_case in [true, false] {
            let mut found: Vec<(usize, usize)> = Vec::new();
            for i in there.iter().copied().filter(|i| !same_case || is_exact(i)) {
                found.extend(self.owner(i, &|c| has(c, same_case)).map(|owner| (i, owner)));
            }
            // One whose whole name this is goes before those of a namespace that was left out.
            let whole = |i: usize| self.classes[i].full_name().eq_ignore_ascii_case(&class);
            if found.iter().any(|f| whole(f.0)) {
                found.retain(|f| whole(f.0));
            }
            match found[..] {
                [] => {}
                [(class, owner)] => return Some(Ok((class, owner, same_case))),
                _ => {
                    let all = found.iter().take(4).map(|(i, _)| {
                        let class = &self.classes[*i];
                        format!("{} ({})", class.full_name(), self.assemblies[class.assembly])
                    });
                    let all = all.collect::<Vec<_>>().join(", ");
                    return Some(Err(format!("'{name}' can be several: {all}")));
                }
            }
        }
        None
    }

    /// How many parents up the first class is that `has` it.
    fn owner(&self, mut class: usize, has: &dyn Fn(&Class) -> bool) -> Option<usize> {
        // From the files alone: the program is not asked about every name that is typed.
        for level in 0..MOST_PARENTS {
            if has(&self.classes[class]) {
                return Some(level);
            }
            let Shape::Object { class: Some(up), .. } = self.classes[class].parent.as_ref()?.shape else { break };
            class = up;
        }
        None
    }

    fn static_address(
        &self,
        memory: &dyn Memory,
        class: usize,
        owner: usize,
        field: &str,
        same_case: bool,
        name: &str,
    ) -> Result<u64, String> {
        let (mut level, mut place) = (0, Place::Unknown);
        self.each_level(memory, class, |index, handle, _| {
            if level == owner {
                let fields = &self.classes[index].fields;
                let at = fields.iter().position(|f| is_static(f, field, same_case));
                let places = handle.map(|handle| self.reader.places(memory, handle, fields)).unwrap_or_default();
                place = at.and_then(|at| places.get(at).copied()).unwrap_or(Place::Unknown);
            }
            level += 1;
            level <= owner
        });
        match place {
            Place::Address(at) => Ok(at),
            _ if self.trouble().is_some() => {
                Err(format!("'{name}' has no address: {}", self.trouble().unwrap_or_default()))
            }
            Place::PerThread => Err(format!("'{name}' is another one for each thread")),
            _ if self.classes[class].generics > 0 => {
                Err(format!("'{name}' is another one for each type that its class is used with"))
            }
            _ => Err(format!("'{name}' has no address until the game uses its class")),
        }
    }

    /// Everything that an object of this class holds, as numbers and pointers: structs inside it are taken apart.
    /// Empty while the game has not used the class.
    pub fn plain_fields(&self, memory: &dyn Memory, class: usize) -> Vec<PlainField> {
        let mut out = Vec::new();
        self.add_plain(memory, class, 0, "", MOST_NESTED, &mut MOST_PLAIN.clone(), &mut out);
        out.truncate(MOST_PLAIN);
        out.sort_by_key(|f| f.offset);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn add_plain(
        &self,
        memory: &dyn Memory,
        class: usize,
        base: i64,
        before: &str,
        depth: usize,
        // How many classes may still be looked at: structs without fields would never fill `out`.
        looks: &mut usize,
        out: &mut Vec<PlainField>,
    ) {
        let Some(left) = looks.checked_sub(1) else { return };
        *looks = left;
        for level in self.look(memory, class) {
            for member in level.fields {
                let Place::Offset(offset) = member.place else { continue };
                if out.len() >= MOST_PLAIN {
                    return;
                }
                let (offset, name) = (base + offset, format!("{before}{}", member.field.name));
                let holds = match member.kind.shape {
                    Shape::Number(number) => Holds::Number(number),
                    Shape::Object { class, .. } => Holds::Pointer(class),
                    Shape::Text | Shape::Array(_) | Shape::Pointer => Holds::Pointer(None),
                    // Of a generic one the places depend on what it was given.
                    Shape::Struct { class: Some(inner), ref with } if depth > 0 && with.is_empty() => {
                        // Offsets are those of one in a box, which has the start of an object before it.
                        let base = offset - self.reader.header() as i64;
                        let before = out.len();
                        self.add_plain(memory, inner, base, &format!("{name}."), depth - 1, looks, out);
                        if out.len() > before {
                            continue;
                        }
                        Holds::Bytes
                    }
                    Shape::Struct { .. } | Shape::Var(_) | Shape::Unknown => Holds::Bytes,
                };
                out.push(PlainField { offset, name, holds });
            }
        }
    }
}

/// Who uses each member. What a class only has from its parent counts for the parent.
fn users(classes: &[Class]) -> Users {
    let has = |class: &Class, name: &str| {
        class.fields.iter().any(|f| f.name == name)
            || class.methods.iter().any(|m| m.name == name)
            || class.properties.iter().any(|p| p.name == name)
    };
    let owner = |mut class: usize, name: &str| {
        for _ in 0..MOST_PARENTS {
            if has(&classes[class], name) {
                return Some(class);
            }
            let Some(Type { shape: Shape::Object { class: Some(up), .. }, .. }) = &classes[class].parent else { break };
            class = *up;
        }
        None
    };
    let mut out = Users::new();
    for (c, class) in classes.iter().enumerate() {
        let methods = class.methods.iter().enumerate().map(|(i, m)| (User::Method(i), &m.uses));
        let properties = class.properties.iter().enumerate().map(|(i, p)| (User::Property(i), &p.uses));
        for (user, uses) in methods.chain(properties) {
            for used in uses {
                let Some(of) = used.class.and_then(|of| owner(of, &used.name)) else { continue };
                // A property that reads itself says nothing.
                if of == c && matches!(user, User::Property(p) if class.properties[p].name == used.name) {
                    continue;
                }
                out.entry((of, used.name.clone())).or_default().push((c, user, used.how));
            }
        }
    }
    out
}

/// Of Unity, .NET or Mono, and not made for this game.
pub fn is_library(assembly: &str) -> bool {
    let name = assembly.to_lowercase();
    let starts =
        ["unity", "system", "mono.", "microsoft.", "icsharpcode.", "nunit.", "mscorlib", "netstandard", "newtonsoft."];
    starts.iter().any(|start| name.starts_with(start))
}

fn is_static(field: &Field, name: &str, same_case: bool) -> bool {
    let is_same = if same_case { field.name == name } else { field.name.eq_ignore_ascii_case(name) };
    field.is_static && !field.is_const && is_same
}

fn is_named(method: &Method, name: &str, same_case: bool) -> bool {
    if same_case { method.name == name } else { method.name.eq_ignore_ascii_case(name) }
}

/// `<Gold>k__BackingField` is what the compiler calls the field behind the property `Gold`. The original takes both.
fn plain_name(name: String) -> String {
    let inner = name.strip_prefix('<').and_then(|n| n.strip_suffix(">k__BackingField"));
    inner.filter(|n| !n.is_empty()).map(str::to_string).unwrap_or(name)
}

/// Without the number of types it takes: `List`1`.
fn split_generic(name: &str) -> (&str, usize) {
    match name.split_once('`') {
        Some((short, count)) => (short, count.parse().unwrap_or(1)),
        None => (name, 0),
    }
}

/// `Game.Player/Stats` as one would write it, without the namespace.
fn short(path: &str) -> String {
    let (outer, inner) = path.split_once('/').map_or((path, None), |(a, b)| (a, Some(b)));
    let outer = outer.rsplit_once('.').map_or(outer, |(_, name)| name);
    let parts = std::iter::once(outer).chain(inner.into_iter().flat_map(|i| i.split('/')));
    parts.map(|part| split_generic(part).0).collect::<Vec<_>>().join(".")
}

/// Classes of all assemblies by their name, to find what a type means.
struct Paths(HashMap<String, Vec<(usize, usize)>>);

impl Paths {
    /// Some files only say that a class has moved to another. So one that is not where it should be, but in only one
    /// other place, is that one.
    fn find(&self, here: usize, names: &HashMap<String, usize>, name: &assembly::Name) -> Option<usize> {
        let all = self.0.get(&name.path)?;
        let wanted = match &name.assembly {
            Some(assembly) => names.get(&assembly.to_lowercase()).copied(),
            None => Some(here),
        };
        let exact = all.iter().find(|(assembly, _)| Some(*assembly) == wanted);
        exact.or(all.first().filter(|_| all.len() == 1)).map(|(_, class)| *class)
    }
}

fn build(all: Vec<assembly::Assembly>) -> (Vec<String>, Vec<Class>) {
    use assembly::{RawClass, Sig};
    const DEEPEST: usize = 16;
    let mut paths = Paths(HashMap::new());
    let mut starts = Vec::new();
    let mut count = 0;
    let names: HashMap<String, usize> = all.iter().enumerate().map(|(i, a)| (a.name.to_lowercase(), i)).collect();
    // The classes around each, the innermost first.
    let line = |classes: &[RawClass], i: usize| {
        let next = |i: &usize| classes.get(*i).and_then(|c| c.outer);
        std::iter::successors(Some(i), next).take(DEEPEST).filter(|i| *i < classes.len()).collect::<Vec<_>>()
    };
    for (a, assembly) in all.iter().enumerate() {
        starts.push(count);
        for i in 0..assembly.classes.len() {
            let line = line(&assembly.classes, i);
            let outer = &assembly.classes[line[line.len() - 1]];
            let inner: Vec<&str> = line.iter().rev().map(|i| assembly.classes[*i].name.as_str()).collect();
            let dot = if outer.namespace.is_empty() { "" } else { "." };
            let path = format!("{}{dot}{}", outer.namespace, inner.join("/"));
            paths.0.entry(path).or_default().push((a, count + i));
        }
        count += assembly.classes.len();
    }
    // What a class is follows from its parent. Only System.Enum itself has that of a struct and is none.
    let kind = |class: &RawClass| match &class.parent {
        _ if class.is_interface => ClassKind::Interface,
        Some(Sig::Class { name, .. }) if name.path == "System.Enum" => ClassKind::Enum,
        Some(Sig::Class { name, .. }) if name.path == "System.MulticastDelegate" => ClassKind::Delegate,
        Some(Sig::Class { name, .. }) if name.path == "System.ValueType" && class.name != "Enum" => ClassKind::Struct,
        _ => ClassKind::Class,
    };
    // The number behind each enum.
    let mut enums: HashMap<usize, Number> = HashMap::new();
    for (a, assembly) in all.iter().enumerate() {
        for (i, class) in assembly.classes.iter().enumerate().filter(|(_, c)| kind(c) == ClassKind::Enum) {
            let value = class.fields.iter().find(|f| !f.is_static).map(|f| &f.sig);
            if let Some(Sig::Simple(simple)) = value
                && let Some((_, Shape::Number(number))) = simple_type(*simple)
            {
                enums.insert(starts[a] + i, number);
            }
        }
    }
    struct Types<'a> {
        paths: &'a Paths,
        names: &'a HashMap<String, usize>,
        enums: &'a HashMap<usize, Number>,
    }
    impl Types<'_> {
        fn of(&self, here: usize, sig: &Sig) -> Type {
            let class = |name: &assembly::Name, is_value: bool, with: Vec<Type>| {
                let class = self.paths.find(here, self.names, name);
                match class.and_then(|c| self.enums.get(&c)) {
                    Some(number) => Shape::Number(*number),
                    None if is_value => Shape::Struct { class, with },
                    None => Shape::Object { class, with },
                }
            };
            let (text, shape) = match sig {
                Sig::Simple(kind) => match simple_type(*kind) {
                    Some((text, shape)) => (text.into(), shape),
                    None => ("?".into(), Shape::Unknown),
                },
                Sig::Class { name, is_value } => (short(&name.path), class(name, *is_value, Vec::new())),
                Sig::Generic { name, is_value, with } => {
                    let with: Vec<Type> = with.iter().map(|sig| self.of(here, sig)).collect();
                    let inside = with.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(", ");
                    (format!("{}<{inside}>", short(&name.path)), class(name, *is_value, with))
                }
                Sig::Array(of) => {
                    let of = self.of(here, of);
                    (format!("{}[]", of.text), Shape::Array(of.into()))
                }
                Sig::Pointer(of) => (format!("{}*", self.of(here, of).text), Shape::Pointer),
                Sig::Ref(of) => return self.of(here, of),
                Sig::Var(i) => (if *i == 0 { "T".into() } else { format!("T{}", i + 1) }, Shape::Var(*i)),
                Sig::Unknown => ("?".into(), Shape::Unknown),
            };
            Type { text, shape }
        }
    }
    let types = Types { paths: &paths, names: &names, enums: &enums };
    let used = |here: usize, list: &[assembly::RawUse]| {
        let one = |u: &assembly::RawUse| Use {
            how: u.how,
            class: u.class.as_ref().and_then(|name| paths.find(here, &names, name)),
            name: if u.how == How::Text { u.name.clone() } else { plain_name(u.name.clone()) },
        };
        list.iter().map(one).collect::<Vec<_>>()
    };
    let mut classes = Vec::with_capacity(count);
    for (a, assembly) in all.iter().enumerate() {
        for (i, class) in assembly.classes.iter().enumerate() {
            let line = line(&assembly.classes, i);
            let outer = &assembly.classes[line[line.len() - 1]];
            let parts: Vec<&str> = line.iter().rev().map(|i| split_generic(&assembly.classes[*i].name).0).collect();
            // A class inside a generic one is generic along with it.
            let generics = line.iter().map(|i| split_generic(&assembly.classes[*i].name).1).sum();
            let field = |f: &assembly::RawField| Field {
                name: plain_name(f.name.clone()),
                kind: types.of(a, &f.sig),
                is_static: f.is_static,
                is_const: f.is_const,
                value: f.value.clone(),
            };
            classes.push(Class {
                assembly: a,
                namespace: outer.namespace.clone(),
                name: parts.join("."),
                parent: class.parent.as_ref().map(|sig| types.of(a, sig)),
                kind: kind(class),
                fields: class.fields.iter().map(field).collect(),
                methods: class
                    .methods
                    .iter()
                    .map(|m| Method {
                        name: m.name.clone(),
                        token: m.token,
                        has_code: m.has_code,
                        is_static: m.is_static,
                        returns: types.of(a, &m.returns),
                        args: m.args.iter().map(|(sig, name)| (types.of(a, sig), name.clone())).collect(),
                        signature: (
                            m.args.iter().map(|(sig, _)| handles::mono_name(sig)).collect::<Vec<_>>().join(","),
                            handles::mono_name(&m.returns),
                        ),
                        uses: used(a, &m.uses),
                    })
                    .collect(),
                properties: class
                    .properties
                    .iter()
                    .map(|p| Property {
                        name: p.name.clone(),
                        kind: types.of(a, &p.kind),
                        is_static: p.is_static,
                        gets: p.gets,
                        sets: p.sets,
                        uses: used(a, &p.uses),
                    })
                    .collect(),
                interfaces: class.interfaces.iter().map(|sig| types.of(a, sig)).collect(),
                generics,
            });
        }
    }
    (all.into_iter().map(|a| a.name).collect(), classes)
}

fn simple_type(kind: u8) -> Option<(&'static str, Shape)> {
    use Number::*;
    Some(match kind {
        0x01 => ("void", Shape::Unknown),
        0x02 => ("bool", Shape::Number(Byte)),
        0x03 => ("char", Shape::Number(Short)),
        0x04 => ("sbyte", Shape::Number(Byte)),
        0x05 => ("byte", Shape::Number(Byte)),
        0x06 => ("short", Shape::Number(Short)),
        0x07 => ("ushort", Shape::Number(Short)),
        0x08 => ("int", Shape::Number(Int)),
        0x09 => ("uint", Shape::Number(Int)),
        0x0a => ("long", Shape::Number(Long)),
        0x0b => ("ulong", Shape::Number(Long)),
        0x0c => ("float", Shape::Number(Float)),
        0x0d => ("double", Shape::Number(Double)),
        0x0e => ("string", Shape::Text),
        0x18 => ("IntPtr", Shape::Pointer),
        0x19 => ("UIntPtr", Shape::Pointer),
        0x1c => ("object", Shape::Object { class: None, with: Vec::new() }),
        _ => return None,
    })
}
