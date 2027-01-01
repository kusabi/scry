//! The code that the game has made of its methods so far.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compiled {
    /// The place of the class in `Metadata::classes`, and the number of the method.
    pub class: usize,
    pub token: u32,
    pub start: u64,
    pub size: u64,
}

#[derive(Default)]
pub struct CompiledCode {
    /// In the order of their addresses.
    all: Vec<Compiled>,
    by_method: HashMap<(usize, u32), u64>,
}

impl CompiledCode {
    pub fn new(mut all: Vec<Compiled>) -> CompiledCode {
        all.sort_by_key(|c| c.start);
        let by_method = all.iter().map(|c| ((c.class, c.token), c.start)).collect();
        CompiledCode { all, by_method }
    }

    /// With one more, which the game has just said.
    pub fn with(&self, one: Compiled) -> CompiledCode {
        let mut all = self.all.clone();
        all.push(one);
        CompiledCode::new(all)
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Where the code of a method starts.
    pub fn start(&self, class: usize, token: u32) -> Option<u64> {
        self.by_method.get(&(class, token)).copied()
    }

    /// The methods with code in this range of addresses.
    pub fn between(&self, from: u64, to: u64) -> impl Iterator<Item = &Compiled> {
        let first = self.all.partition_point(|c| c.start + c.size <= from);
        self.all[first..].iter().take_while(move |c| c.start < to)
    }

    /// The method that has this address in its code.
    pub fn at(&self, address: u64) -> Option<&Compiled> {
        let after = self.all.partition_point(|c| c.start <= address);
        self.all[..after].last().filter(|c| address - c.start < c.size)
    }
}
