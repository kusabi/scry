//! What scripts ask a game's runtime about, answered from what was read and from the game's memory. Nothing that a
//! script says is ever handed to the runtime: a class or method is found here again by its place in what was read.

use super::assembly::Sig;
use super::{Metadata, Shape, is_library};
use crate::Memory;

impl Metadata {
    /// The class that is `up` parents above this one, with what the game knows it by. That of a generic parent is its
    /// own for each type it is used with, so it can only be named this way. None where there is no such parent.
    pub fn level(&self, memory: &dyn Memory, class: usize, up: usize) -> Option<(usize, Option<u64>)> {
        self.classes.get(class)?;
        let (mut at, mut found) = (0, None);
        self.each_level(memory, class, |index, handle, _| {
            if at == up {
                found = Some((index, handle));
            }
            at += 1;
            found.is_none()
        });
        found
    }

    /// The class of this namespace and name, made for so many other types. Upper and lower case only count where it
    /// matters, and the game's own go before those of libraries. None: no such class. An error: it can be several.
    pub fn find_class(&self, namespace: &str, name: &str, generics: usize) -> Option<Result<usize, String>> {
        let name = name.replace(['+', '/'], ".");
        let full = if namespace.is_empty() { name.clone() } else { format!("{namespace}.{name}") };
        let there = self.names.get(&full.to_lowercase())?;
        for same_case in [true, false] {
            let same = |a: &str, b: &str| if same_case { a == b } else { a.eq_ignore_ascii_case(b) };
            let fits = |i: &usize| {
                let class = &self.classes[*i];
                class.generics == generics && same(&class.namespace, namespace) && same(&class.name, &name)
            };
            let mut found: Vec<usize> = there.iter().map(|i| *i as usize).filter(fits).collect();
            let own = |i: &usize| !is_library(&self.assemblies[self.classes[*i].assembly]);
            if found.iter().any(own) {
                found.retain(own);
            }
            match found[..] {
                [] => {}
                [class] => return Some(Ok(class)),
                _ => {
                    let all = found.iter().take(4).map(|i| self.assemblies[self.classes[*i].assembly].as_str());
                    let all = all.collect::<Vec<_>>().join(", ");
                    return Some(Err(format!("'{full}' can be several, in {all}")));
                }
            }
        }
        None
    }

    /// Where the class's static fields are kept. None until the game has used it.
    pub fn static_data(&self, memory: &dyn Memory, handle: u64) -> Option<u64> {
        self.reader.static_data(memory, handle)
    }

    /// What the runtime calls the table of the class's methods.
    pub fn vtable(&self, memory: &dyn Memory, handle: u64) -> Option<u64> {
        self.reader.vtable(memory, handle)
    }

    /// The parts of the game that code is loaded in, the first one first.
    pub fn domains(&self) -> &[u64] {
        self.reader.domains()
    }

    /// The class that a class is made from, if it was read.
    pub fn parent_class(&self, class: usize) -> Option<usize> {
        match self.classes.get(class)?.parent.as_ref()?.shape {
            Shape::Object { class, .. } => class,
            _ => None,
        }
    }
}

/// A type as Mono writes it in the signature of a method, which is what tables compare with.
pub(super) fn mono_name(sig: &Sig) -> String {
    const SIMPLE: [&str; 14] = [
        "void", "bool", "char", "sbyte", "byte", "int16", "uint16", "int", "uint", "long", "ulong", "single", "double",
        "string",
    ];
    match sig {
        Sig::Simple(kind @ 1..=0x0e) => SIMPLE[*kind as usize - 1].into(),
        Sig::Simple(0x18) => "intptr".into(),
        Sig::Simple(0x19) => "uintptr".into(),
        Sig::Simple(0x1c) => "object".into(),
        Sig::Class { name, .. } => name.path.clone(),
        Sig::Generic { name, with, .. } => {
            format!("{}<{}>", name.path, with.iter().map(mono_name).collect::<Vec<_>>().join(", "))
        }
        Sig::Array(of) => format!("{}[]", mono_name(of)),
        Sig::Pointer(of) => format!("{}*", mono_name(of)),
        Sig::Ref(of) => format!("{}&", mono_name(of)),
        Sig::Var(i) => format!("!{i}"),
        _ => "?".into(),
    }
}
