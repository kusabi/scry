//! Reading a module's code once.

use scry_core::Memory;
use scry_core::code::references;
use scry_core::dissect::{Library, ModuleCode};
use scry_core::process::{Module, Process, Region};
use std::hint::black_box;

const BASE: u64 = 0x10000;

/// A page of code, then one that can be written.
struct Made(Vec<u8>);

impl Memory for Made {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let at = address.wrapping_sub(BASE) as usize;
        self.0.get(at..at.saturating_add(out.len())).map(|b| out.copy_from_slice(b)).is_some()
    }
}

/// An instruction at `at` that ends in the four bytes from there to `to`.
fn put(bytes: &mut [u8], at: usize, code: &[u8], to: usize) {
    bytes[at..at + code.len()].copy_from_slice(code);
    let end = at + code.len() + 4;
    bytes[end - 4..end].copy_from_slice(&(to as i32 - end as i32).to_le_bytes());
}

fn region(base: u64, writable: bool, executable: bool) -> Region {
    Region { base, size: 0x1000, writable, executable, mapped: false }
}

#[test]
fn a_module_that_was_read_answers_who_uses_what() {
    let mut bytes = vec![0xcc; 0x2000];
    bytes[0x1000..].fill(0);
    put(&mut bytes, 0, &[0x48, 0x8d, 0x0d], 0x1800); // lea rcx, [text]
    put(&mut bytes, 7, &[0xe8], 0x100); // call
    put(&mut bytes, 12, &[0x48, 0x8b, 0x05], 0x1010); // mov rax, [pointer]
    put(&mut bytes, 19, &[0x48, 0x8d, 0x15], 0x1840); // lea rdx, [wide text]
    bytes[0x1800..0x1811].copy_from_slice(b"Not enough gold\0\0");
    let wide: Vec<u8> = "Level up\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes[0x1840..0x1840 + wide.len()].copy_from_slice(&wide);
    bytes[0x1010..0x1018].copy_from_slice(&(BASE + 0x1900).to_le_bytes());
    let memory = Made(bytes);
    let module = Module { name: "made.exe".into(), path: String::new(), base: BASE, size: 0x2000 };
    let regions = [region(BASE, false, true), region(BASE + 0x1000, true, false)];
    let code = ModuleCode::read(&memory, &module, &regions, true, &|| false).unwrap();

    assert_eq!(code.references(&memory, BASE + 0x100), [BASE + 7]);
    assert_eq!(code.references(&memory, BASE + 0x1010), [BASE + 12]);
    // A text is found whatever its capitals, and only what the code uses.
    assert_eq!(code.texts_with("enough GOLD").collect::<Vec<_>>(), [(BASE + 0x1800, "Not enough gold")]);
    assert_eq!(code.texts_with("level").collect::<Vec<_>>(), [(BASE + 0x1840, "Level up")]);
    assert_eq!(code.static_pointers(&memory, &regions), [(BASE + 0x1010, 1)]);

    // A script took the call away.
    let mut changed = memory.0.clone();
    changed[7..12].fill(0x90);
    assert_eq!(code.references(&Made(changed), BASE + 0x100), [0u64; 0]);
}

#[inline(never)]
fn called(x: u64) -> u64 {
    black_box(x * 3)
}

#[inline(never)]
fn calling(x: u64) -> u64 {
    black_box(called(black_box(x)) + called(x + 1))
}

/// What was read says the same as a search through all code, and is only read once.
#[test]
fn it_finds_what_a_search_finds() {
    black_box(calling(black_box(2)));
    let process = Process::open(std::process::id()).unwrap();
    let (modules, regions) = (process.modules().unwrap(), process.regions());
    let library = Library::default();
    let first = library.read(&process, &modules[0], &regions, process.is_64).unwrap();
    let again = library.read(&process, &modules[0], &regions, process.is_64).unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &again));

    let target = called as *const () as u64;
    let searched = references(&process, &regions, process.is_64, target, &|| false);
    let read = library.references(&process, &modules, &regions, process.is_64, target, &|| false);
    assert!(searched.len() >= 2, "{searched:X?}");
    assert_eq!(read, searched);
}
