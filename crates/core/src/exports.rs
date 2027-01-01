//! Functions that modules offer by name, such as `kernel32.Sleep`.

use crate::Memory;
use crate::process::Module;

fn u32s(memory: &dyn Memory, at: u64, count: usize) -> Option<Vec<u32>> {
    let raw = memory.read_vec(at, count.checked_mul(4)?)?;
    Some(raw.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect())
}

fn text(memory: &dyn Memory, at: u64) -> Option<String> {
    let mut raw = vec![0; 256];
    memory.read_parts(at, &mut raw);
    raw.truncate(raw.iter().position(|b| *b == 0)?);
    String::from_utf8(raw).ok()
}

/// `name` is `Sleep`, or `kernel32.Sleep` with or without `.dll`.
pub fn find(memory: &dyn Memory, modules: &[Module], name: &str) -> Option<u64> {
    find_deep(memory, modules, name, 0)
}

fn find_deep(memory: &dyn Memory, modules: &[Module], name: &str, depth: u32) -> Option<u64> {
    if depth > 4 {
        return None;
    }
    if let Some((module, function)) = name.rsplit_once(['.', '!']) {
        let same = |m: &&Module| {
            let own = m.name.to_lowercase();
            let wanted = module.to_lowercase();
            own == wanted || own.rsplit_once('.').is_some_and(|(stem, _)| stem == wanted)
        };
        if let Some(module) = modules.iter().find(same) {
            return in_module(memory, modules, module, function, depth);
        }
        // Windows forwards through sets of modules that do not exist as such.
        let is_set = module.to_lowercase().starts_with("api-ms-") || module.to_lowercase().starts_with("ext-ms-");
        return if is_set { find_deep(memory, modules, function, depth + 1) } else { None };
    }
    modules.iter().find_map(|m| in_module(memory, modules, m, name, depth))
}

/// All that a module offers itself by name: how far into it, and the name. What it forwards elsewhere is not in it.
pub fn list(memory: &dyn Memory, module: &Module) -> Vec<(u32, String)> {
    list_of(memory, module.base).unwrap_or_default()
}

fn list_of(memory: &dyn Memory, base: u64) -> Option<Vec<(u32, String)>> {
    let header = base + *u32s(memory, base + 0x3c, 1)?.first()? as u64;
    let magic = memory.read_vec(header + 0x18, 2)?;
    let directory = header + 0x18 + if magic == [0x0b, 0x02] { 0x70 } else { 0x60 };
    let [table, size] = u32s(memory, directory, 2)?[..] else { return None };
    if table == 0 {
        return None;
    }
    // The lists and the names lie in the directory, so one read has them all.
    let mut all = vec![0; (size as usize).min(1 << 24)];
    memory.read_parts(base + table as u64, &mut all);
    let part = |rva: u32, len: usize| all.get(rva.checked_sub(table)? as usize..)?.get(..len);
    let number = |rva: u32| Some(u32::from_le_bytes(part(rva, 4)?.try_into().ok()?));
    let count = number(table + 0x18)?.min(1 << 20);
    let [functions, names, numbers] = [number(table + 0x1c)?, number(table + 0x20)?, number(table + 0x24)?];
    let found = (0..count).filter_map(|i| {
        let ordinal = u16::from_le_bytes(part(numbers.checked_add(i * 2)?, 2)?.try_into().ok()?) as u32;
        let to = number(functions.checked_add(ordinal * 4)?)?;
        let name = number(names.checked_add(i * 4)?)?;
        let rest = all.get(name.checked_sub(table)? as usize..)?;
        let name = std::str::from_utf8(&rest[..rest.iter().position(|b| *b == 0)?]).ok()?;
        let is_forward = (table..table.saturating_add(size)).contains(&to);
        (!is_forward).then(|| (to, name.to_string()))
    });
    Some(found.collect())
}

fn in_module(memory: &dyn Memory, modules: &[Module], module: &Module, name: &str, depth: u32) -> Option<u64> {
    let base = module.base;
    let header = base + *u32s(memory, base + 0x3c, 1)?.first()? as u64;
    let magic = memory.read_vec(header + 0x18, 2)?;
    let directory = header + 0x18 + if magic == [0x0b, 0x02] { 0x70 } else { 0x60 };
    let [table, size] = u32s(memory, directory, 2)?[..] else { return None };
    if table == 0 {
        return None;
    }
    let [functions, names, numbers] = u32s(memory, base + table as u64 + 0x1c, 3)?[..] else { return None };
    let count = *u32s(memory, base + table as u64 + 0x18, 1)?.first()? as usize;
    let list = u32s(memory, base + names as u64, count.min(1 << 20))?;
    // Sorted by name, as Windows itself relies on.
    let at = |i: usize| text(memory, base + list[i] as u64);
    let (mut low, mut high) = (0, list.len());
    while low < high {
        let middle = (low + high) / 2;
        match at(middle)?.as_str().cmp(name) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => {
                let raw = memory.read_vec(base + numbers as u64 + middle as u64 * 2, 2)?;
                let number = u16::from_le_bytes([raw[0], raw[1]]) as u64;
                let to = *u32s(memory, base + functions as u64 + number * 4, 1)?.first()?;
                if (table..table.saturating_add(size)).contains(&to) {
                    return find_deep(memory, modules, &text(memory, base + to as u64)?, depth + 1);
                }
                return Some(base + to as u64);
            }
        }
    }
    None
}
