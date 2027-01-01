//! Address expressions as the original writes them: `"game.exe"+1A0`, `[[party]+18]+4`.
//! Numbers are hexadecimal. Brackets read a pointer.

use crate::Memory;
use crate::process::Module;

pub struct Context<'a> {
    pub memory: &'a dyn Memory,
    pub modules: &'a [Module],
    pub pointer_size: usize,
    /// Anything that is not a number or a module.
    pub symbol: &'a dyn Fn(&str) -> Option<u64>,
}

impl Context<'_> {
    pub fn eval(&self, text: &str) -> Result<u64, String> {
        let mut parser = Parser { context: self, rest: text.trim() };
        let value = parser.sum()?;
        if parser.rest.is_empty() { Ok(value) } else { Err(format!("did not expect '{}'", parser.rest)) }
    }

    pub fn read_pointer(&self, address: u64) -> Result<u64, String> {
        let mut raw = [0; 8];
        if self.memory.read(address, &mut raw[..self.pointer_size]) {
            Ok(u64::from_le_bytes(raw))
        } else {
            Err(format!("cannot read a pointer at {address:X}"))
        }
    }

    /// The offsets are in table order: the first one is added last.
    pub fn follow(&self, base: u64, offsets: &[String]) -> Result<u64, String> {
        offsets.iter().rev().try_fold(base, |at, offset| {
            let offset = if offset.trim().is_empty() { 0 } else { self.eval(offset)? };
            Ok(self.wrap(self.read_pointer(at)?.wrapping_add(offset)))
        })
    }

    pub fn wrap(&self, address: u64) -> u64 {
        if self.pointer_size == 4 { address & 0xffff_ffff } else { address }
    }
}

struct Parser<'a> {
    context: &'a Context<'a>,
    rest: &'a str,
}

impl<'a> Parser<'a> {
    fn take(&mut self, mark: char) -> bool {
        match self.rest.trim_start().strip_prefix(mark) {
            Some(rest) => {
                self.rest = rest.trim_start();
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, mark: char) -> Result<(), String> {
        if self.take(mark) { Ok(()) } else { Err(format!("missing '{mark}'")) }
    }

    fn sum(&mut self) -> Result<u64, String> {
        // A sign in front counts from zero, as in the offset "-8".
        let mut value = if self.rest.starts_with(['-', '+']) { 0 } else { self.product()? };
        loop {
            if self.take('+') {
                value = value.wrapping_add(self.product()?);
            } else if self.take('-') {
                value = value.wrapping_sub(self.product()?);
            } else {
                return Ok(self.context.wrap(value));
            }
        }
    }

    fn product(&mut self) -> Result<u64, String> {
        let mut value = self.atom()?;
        while self.take('*') {
            value = value.wrapping_mul(self.atom()?);
        }
        Ok(value)
    }

    fn atom(&mut self) -> Result<u64, String> {
        if self.take('[') {
            let at = self.sum()?;
            self.expect(']')?;
            return self.context.read_pointer(at);
        }
        if self.take('(') {
            let value = self.sum()?;
            self.expect(')')?;
            return Ok(value);
        }
        if self.take('"') {
            let (name, rest) = self.rest.split_once('"').ok_or("missing '\"'")?;
            self.rest = rest.trim_start();
            return self.named(name);
        }
        // Module names may hold spaces, dashes and plus signs, so they are matched first.
        let module = self.context.modules.iter().filter(|m| {
            self.rest.get(..m.name.len()).is_some_and(|start| start.eq_ignore_ascii_case(&m.name))
                && !self.rest[m.name.len()..].starts_with(is_name)
        });
        if let Some(module) = module.max_by_key(|m| m.name.len()) {
            self.rest = self.rest[module.name.len()..].trim_start();
            return Ok(module.base);
        }
        // `module.Function`, also where the module's name would not do as a name, such as `game-x64.main`.
        if let Some(prefix) = self.qualifier() {
            let after = &self.rest[prefix..];
            let len = prefix + after.find(|c| !is_name(c)).unwrap_or(after.len());
            let (name, rest) = self.rest.split_at(len);
            self.rest = rest.trim_start();
            return self.named(name);
        }
        let len = self.rest.find(|c| !is_name(c)).unwrap_or(self.rest.len());
        if len == 0 {
            return Err(match self.rest.chars().next() {
                Some(c) => format!("did not expect '{c}'"),
                None => "an address is missing".into(),
            });
        }
        let (name, rest) = self.rest.split_at(len);
        self.rest = rest.trim_start();
        let digits = name.strip_prefix("0x").or(name.strip_prefix("0X")).or(name.strip_prefix('$')).unwrap_or(name);
        match u64::from_str_radix(digits, 16) {
            Ok(number) => Ok(number),
            Err(_) => self.named(name),
        }
    }

    /// How long the `module.` or `module!` is that the text starts with.
    fn qualifier(&self) -> Option<usize> {
        let names =
            self.context.modules.iter().flat_map(|m| {
                [Some(m.name.as_str()), m.name.rsplit_once('.').map(|(stem, _)| stem)].into_iter().flatten()
            });
        let found = names.filter(|name| {
            self.rest.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name))
                && self.rest[name.len()..].starts_with(['.', '!'])
        });
        found.map(|name| name.len() + 1).max()
    }

    fn named(&self, name: &str) -> Result<u64, String> {
        let module = self.context.modules.iter().find(|m| m.name.eq_ignore_ascii_case(name));
        module.map(|m| m.base).or_else(|| (self.context.symbol)(name)).ok_or_else(|| format!("'{name}' is unknown"))
    }
}

/// What a name may be made of when it is not in quotes.
pub fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '!' | '?' | '@' | '$' | '#' | '~')
}

/// `"game.exe"+1A0` inside a module, plain hexadecimal elsewhere.
pub fn describe(address: u64, modules: &[Module]) -> String {
    match module_at(address, modules) {
        Some(m) => format!("\"{}\"+{:X}", m.name, address - m.base),
        None => format!("{address:X}"),
    }
}

/// The module that a script means. `$process` is what the original calls the program itself.
pub fn module_named<'a>(modules: &'a [Module], process: &str, wanted: &str) -> Option<&'a Module> {
    let wanted = if wanted.eq_ignore_ascii_case("$process") { process } else { wanted };
    modules.iter().find(|m| m.name.eq_ignore_ascii_case(wanted))
}

pub fn module_at(address: u64, modules: &[Module]) -> Option<&Module> {
    modules.iter().find(|m| address >= m.base && address - m.base < m.size)
}
