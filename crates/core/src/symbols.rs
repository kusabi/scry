//! What modules call the places in them, such as `kernel32.Sleep`: the names they export, and those of their debug
//! symbols (PDB) where a file of them is on this computer. Nothing is downloaded.
//!
//! A module is read when first asked about; its PDB in the background, as it may be large.

use crate::Memory;
use crate::address::module_at;
use crate::calls::function_start;
use crate::exports;
use crate::process::Module;
use pdb::FallibleIterator;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

struct Symbol {
    rva: u32,
    /// How long the function is, where the debug symbols say it.
    len: u32,
    name: String,
}

#[derive(Default)]
struct Table {
    exports: Vec<Symbol>,
    debug: Arc<OnceLock<Vec<Symbol>>>,
}

type Game = Arc<dyn Memory + Send + Sync>;

#[derive(Default)]
pub struct Symbols {
    game: Option<Game>,
    is_64: bool,
    modules: Arc<Vec<Module>>,
    tables: Vec<Arc<OnceLock<Table>>>,
    /// Addresses are to be shown as module+offset.
    hidden: Arc<AtomicBool>,
}

impl Symbols {
    pub fn new(game: Game, is_64: bool, modules: Arc<Vec<Module>>, hidden: Arc<AtomicBool>) -> Self {
        let tables = modules.iter().map(|_| Default::default()).collect();
        Self { game: Some(game), is_64, modules, tables, hidden }
    }

    /// The same game with other modules loaded. What was read is kept.
    pub fn with_modules(&self, modules: Arc<Vec<Module>>) -> Self {
        let kept = |m: &Module| {
            let at = self.modules.iter().position(|old| old.base == m.base && old.path == m.path);
            at.map(|i| self.tables[i].clone()).unwrap_or_default()
        };
        let tables = modules.iter().map(kept).collect();
        Self { game: self.game.clone(), is_64: self.is_64, modules, tables, hidden: self.hidden.clone() }
    }

    /// Whether names are wanted where an address is shown. Who names a function asks [`Self::at_start`] all the same.
    pub fn is_shown(&self) -> bool {
        !self.hidden.load(Relaxed)
    }

    fn table(&self, module: &Module) -> Option<&Table> {
        let game = self.game.as_ref()?;
        let index = self.modules.iter().position(|m| m.base == module.base)?;
        Some(self.tables[index].get_or_init(|| read(game, module)))
    }

    /// The symbol at or before an address, and how far behind it that is.
    fn before(&self, address: u64) -> Option<(&Module, &Symbol, u64)> {
        let module = module_at(address, &self.modules)?;
        let table = self.table(module)?;
        let rva = (address - module.base) as u32;
        let last = |list: &'_ [Symbol]| list.partition_point(|s| s.rva <= rva).checked_sub(1);
        let export = last(&table.exports).map(|i| &table.exports[i]);
        let debug = table.debug.get().and_then(|list| last(list).map(|i| &list[i]));
        // The nearer one; of two at one place the exported name, which is the one other programs know.
        let symbol = match (export, debug) {
            (Some(e), Some(d)) if d.rva > e.rva => d,
            (Some(e), _) => e,
            (None, d) => d?,
        };
        Some((module, symbol, (rva - symbol.rva) as u64))
    }

    /// The name of what starts right here.
    pub fn at_start(&self, address: u64) -> Option<String> {
        let (module, symbol, offset) = self.before(address)?;
        (offset == 0).then(|| qualified(module, &symbol.name))
    }

    /// `kernel32.Sleep`, or `kernel32.Sleep+12` for a place that is known to be in that function: by the debug symbols
    /// or the unwind tables of a 64-bit module. Without either only its start has the name.
    pub fn name(&self, address: u64) -> Option<String> {
        let (module, symbol, offset) = self.before(address)?;
        let name = qualified(module, &symbol.name);
        if offset == 0 {
            return Some(name);
        }
        let is_inside = offset < symbol.len as u64 || {
            let game = self.game.as_deref()?;
            self.is_64 && function_start(game, &self.modules, address) == Some(address - offset)
        };
        is_inside.then(|| format!("{name}+{offset:X}"))
    }

    /// The address of `module.Function` or `module!Function`.
    pub fn find(&self, text: &str) -> Option<u64> {
        let game = self.game.as_deref()?;
        let lower = text.to_lowercase();
        // The longest first: `game.exe.main` is `main` of `game.exe`, not `exe.main` of `game`.
        let named =
            self.modules.iter().flat_map(|m| [(m.name.as_str(), m), (stem(&m.name), m)]).filter(|(n, _)| {
                lower.strip_prefix(&n.to_lowercase()).is_some_and(|rest| rest.starts_with(['.', '!']))
            });
        let (prefix, module) = named.max_by_key(|(n, _)| n.len())?;
        let function = text.get(prefix.len() + 1..)?;
        if let Some(at) = exports::find(game, &self.modules, &format!("{}.{function}", module.name)) {
            return Some(at);
        }
        let table = self.table(module)?;
        // Asked for by name, so it is worth waiting for the file.
        let found = table.debug.wait().iter().find(|s| s.name == function)?;
        Some(module.base + found.rva as u64)
    }
}

/// A module's name without `.dll` or `.exe`.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, end)) if end.eq_ignore_ascii_case("dll") || end.eq_ignore_ascii_case("exe") => stem,
        _ => name,
    }
}

fn qualified(module: &Module, name: &str) -> String {
    format!("{}.{name}", stem(&module.name))
}

fn read(game: &Game, module: &Module) -> Table {
    let mut exports: Vec<Symbol> =
        exports::list(&**game, module).into_iter().map(|(rva, name)| Symbol { rva, len: 0, name }).collect();
    // `Zw...` is another name for the `Nt...` that one calls.
    exports.sort_by(|a, b| (a.rva, a.name.starts_with("Zw"), &a.name).cmp(&(b.rva, b.name.starts_with("Zw"), &b.name)));
    exports.dedup_by_key(|s| s.rva);
    let debug = Arc::new(OnceLock::new());
    match wanted_pdb(&**game, module) {
        Some((guid, files)) => {
            let out = debug.clone();
            std::thread::spawn(move || {
                let found = files.iter().find_map(|file| read_pdb(file, guid));
                let _ = out.set(found.unwrap_or_default());
            });
        }
        None => _ = debug.set(Vec::new()),
    }
    Table { exports, debug }
}

/// What the module says of its debug symbols: which ones they are, and where they may be.
fn wanted_pdb(game: &dyn Memory, module: &Module) -> Option<([u8; 16], Vec<PathBuf>)> {
    let base = module.base;
    let u32_at = |at: u64| Some(u32::from_le_bytes(game.read_vec(at, 4)?.try_into().ok()?));
    let header = base + u32_at(base + 0x3c)? as u64;
    let magic = game.read_vec(header + 0x18, 2)?;
    let directories = header + 0x18 + if magic == [0x0b, 0x02] { 0x70 } else { 0x60 };
    let table = u32_at(directories + 6 * 8)? as u64;
    let count = (u32_at(directories + 6 * 8 + 4)? / 28).min(16) as u64;
    // Of the CodeView kind.
    let entry = (0..count).map(|i| base + table + i * 28).find(|at| u32_at(at + 12) == Some(2))?;
    let size = u32_at(entry + 16)?.min(1024) as usize;
    let record = game.read_vec(base + u32_at(entry + 20)? as u64, size)?;
    let path = record.get(24..).filter(|_| record.starts_with(b"RSDS"))?;
    let path = String::from_utf8_lossy(path.split(|b| *b == 0).next()?).into_owned();
    let guid = record[4..20].try_into().ok()?;
    let file = path.rsplit(['\\', '/']).next()?;
    let mut files = vec![Path::new(&module.path).with_file_name(file)];
    // Only a drive of this computer: the module must not make us ask a server.
    if path.as_bytes().get(1) == Some(&b':') {
        files.push(path.into());
    }
    Some((guid, files))
}

fn read_pdb(file: &Path, guid: [u8; 16]) -> Option<Vec<Symbol>> {
    let mut pdb = pdb::PDB::open(std::fs::File::open(file).ok()?).ok()?;
    // The module has the first three parts of it the other way round.
    let mut wanted = guid;
    wanted[..4].reverse();
    wanted[4..6].reverse();
    wanted[6..8].reverse();
    if *pdb.pdb_information().ok()?.guid.as_bytes() != wanted {
        return None;
    }
    let addresses = pdb.address_map().ok()?;
    let mut found = Vec::new();
    let add = |data: pdb::SymbolData, found: &mut Vec<Symbol>| {
        let (offset, len, name) = match data {
            pdb::SymbolData::Procedure(p) => (p.offset, p.len, p.name),
            pdb::SymbolData::Public(p) => (p.offset, 0, p.name),
            pdb::SymbolData::Data(d) => (d.offset, 0, d.name),
            _ => return,
        };
        let name = name.to_string().into_owned();
        // Encoded C++ names and the compiler's own say nothing to a person.
        if name.starts_with(['?', '$']) || name.starts_with("__unwind") {
            return;
        }
        if let Some(rva) = offset.to_rva(&addresses) {
            found.push(Symbol { rva: rva.0, len, name });
        }
    };
    let global = pdb.global_symbols().ok()?;
    let mut symbols = global.iter();
    while let Ok(Some(symbol)) = symbols.next() {
        if let Ok(data) = symbol.parse() {
            add(data, &mut found);
        }
    }
    let information = pdb.debug_information().ok()?;
    let mut units = information.modules().ok()?;
    while let Ok(Some(unit)) = units.next() {
        let Ok(Some(unit)) = pdb.module_info(&unit) else { continue };
        let Ok(mut symbols) = unit.symbols() else { continue };
        while let Ok(Some(symbol)) = symbols.next() {
            if let Ok(data @ pdb::SymbolData::Procedure(_)) = symbol.parse() {
                add(data, &mut found);
            }
        }
    }
    // Of several at one place the one with a length, which also has the readable name.
    found.sort_by(|a, b| (a.rva, b.len).cmp(&(b.rva, a.len)));
    found.dedup_by_key(|s| s.rva);
    Some(found)
}
