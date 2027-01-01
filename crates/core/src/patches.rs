//! Code that differs from the file it was loaded from: what a script, a leftover cheat or the game changed.

use crate::Memory;
use crate::process::Module;

/// Runs of equal bytes shorter than this do not split a change in two.
const JOIN: usize = 4;
/// More than this is no patching but a module that does not match its file.
const MOST: usize = 5000;

/// One stretch of code that is not as the file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub address: u64,
    /// As the file has it, with relocations done.
    pub original: Vec<u8>,
    /// As it is in memory now.
    pub now: Vec<u8>,
}

fn u16_at(raw: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(raw: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(raw.get(at..at + 8)?.try_into().ok()?))
}

struct Section {
    rva: usize,
    size: usize,
    file: usize,
    raw: usize,
    code: bool,
}

/// The code of `module` that differs from its file. Needs the file to be there and a Windows executable.
pub fn changed_code(memory: &dyn Memory, module: &Module, stop: &dyn Fn() -> bool) -> Result<Vec<Patch>, String> {
    let file = std::fs::read(&module.path).map_err(|e| format!("cannot read {}: {e}", module.path))?;
    compare(memory, &file, module.base, stop)
}

/// [`changed_code`] with the file already read.
pub fn compare(memory: &dyn Memory, file: &[u8], base: u64, stop: &dyn Fn() -> bool) -> Result<Vec<Patch>, String> {
    let not_pe = || "this is not a Windows program or library".to_string();
    if file.get(..2) != Some(b"MZ") {
        return Err(not_pe());
    }
    let header = u32_at(file, 0x3c).ok_or_else(not_pe)? as usize;
    if file.get(header..header + 4) != Some(b"PE\0\0") {
        return Err(not_pe());
    }
    let count = u16_at(file, header + 6).ok_or_else(not_pe)?;
    let optional_size = u16_at(file, header + 20).ok_or_else(not_pe)?;
    let optional = header + 24;
    let is_64 = u16_at(file, optional) == Some(0x20b);
    let image_base = if is_64 { u64_at(file, optional + 24) } else { u32_at(file, optional + 28).map(u64::from) };
    let image_base = image_base.ok_or_else(not_pe)?;
    let directories = optional + if is_64 { 0x70 } else { 0x60 };
    let reloc = (u32_at(file, directories + 5 * 8).ok_or_else(not_pe)? as usize, u32_at(file, directories + 5 * 8 + 4));
    let mut sections = Vec::new();
    for i in 0..count {
        let at = optional + optional_size + i * 40;
        let virtual_size = u32_at(file, at + 8).ok_or_else(not_pe)? as usize;
        let raw = u32_at(file, at + 16).ok_or_else(not_pe)? as usize;
        let characteristics = u32_at(file, at + 36).ok_or_else(not_pe)?;
        sections.push(Section {
            rva: u32_at(file, at + 12).ok_or_else(not_pe)? as usize,
            size: if virtual_size == 0 { raw } else { virtual_size },
            file: u32_at(file, at + 20).ok_or_else(not_pe)? as usize,
            raw,
            code: characteristics & 0x2000_0020 != 0,
        });
    }
    // What the loader makes of each code section: the file's bytes, then zeros.
    let mut images: Vec<Vec<u8>> = sections
        .iter()
        .map(|s| {
            let mut bytes = vec![0; s.size];
            if s.code {
                let from = file.get(s.file..).unwrap_or_default();
                let n = s.raw.min(s.size).min(from.len());
                bytes[..n].copy_from_slice(&from[..n]);
            }
            bytes
        })
        .collect();
    let delta = base.wrapping_sub(image_base);
    if delta != 0
        && let Some(size) = reloc.1.map(|s| s as usize).filter(|_| reloc.0 != 0)
    {
        let table = sections.iter().find(|s| (s.rva..s.rva + s.raw).contains(&reloc.0));
        let at = table.map(|s| s.file + reloc.0 - s.rva).ok_or("the relocations are not in the file")?;
        let table = file.get(at..(at + size).min(file.len())).ok_or("the relocations are not in the file")?;
        let mut block = 0;
        while block + 8 <= table.len() {
            let page = u32_at(table, block).unwrap_or(0) as usize;
            let len = (u32_at(table, block + 4).unwrap_or(0) as usize).max(8);
            for entry in (block + 8..(block + len).min(table.len())).step_by(2) {
                let entry = u16_at(table, entry).unwrap_or(0);
                let (kind, rva) = (entry >> 12, page + (entry & 0xfff));
                let Some(i) = sections.iter().position(|s| s.code && (s.rva..s.rva + s.size).contains(&rva)) else {
                    continue;
                };
                let place = rva - sections[i].rva;
                let image = &mut images[i];
                match kind {
                    3 if place + 4 <= image.len() => {
                        let value = u32_at(image, place).unwrap_or(0).wrapping_add(delta as u32);
                        image[place..place + 4].copy_from_slice(&value.to_le_bytes());
                    }
                    10 if place + 8 <= image.len() => {
                        let value = u64_at(image, place).unwrap_or(0).wrapping_add(delta);
                        image[place..place + 8].copy_from_slice(&value.to_le_bytes());
                    }
                    _ => {}
                }
            }
            block += len;
        }
    }
    let mut found = Vec::new();
    for (section, original) in sections.iter().zip(&images) {
        if !section.code || original.is_empty() {
            continue;
        }
        let at = base + section.rva as u64;
        let mut now = vec![0; original.len()];
        let failed = memory.read_parts(at, &mut now);
        let unreadable = |i: usize| failed.iter().any(|f| f.contains(&i));
        let mut i = 0;
        while i < original.len() {
            if stop() {
                return Ok(found);
            }
            if original[i] == now[i] || unreadable(i) {
                i += 1;
                continue;
            }
            // Up to the last difference that is followed by more than `JOIN` equal bytes.
            let (start, mut end, mut equal) = (i, i, 0);
            while i < original.len() && equal < JOIN {
                if original[i] != now[i] && !unreadable(i) {
                    end = i + 1;
                    equal = 0;
                } else {
                    equal += 1;
                }
                i += 1;
            }
            found.push(Patch {
                address: at + start as u64,
                original: original[start..end].to_vec(),
                now: now[start..end].to_vec(),
            });
            if found.len() > MOST {
                return Err(format!("more than {MOST} changes: the file is probably not the one that was loaded"));
            }
        }
    }
    Ok(found)
}
