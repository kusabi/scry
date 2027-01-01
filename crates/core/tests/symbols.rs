use scry_core::Memory;
use scry_core::address::Context;
use scry_core::process::{Module, Process};
use scry_core::symbols::Symbols;
use std::sync::Arc;

struct Nothing;
impl Memory for Nothing {
    fn read(&self, _: u64, _: &mut [u8]) -> bool {
        false
    }
}

#[test]
fn a_function_of_a_module_is_typed_with_its_module() {
    let module = |name: &str, base| Module { name: name.into(), path: String::new(), base, size: 0x1000 };
    let modules = [module("game-x64.exe", 0x10000), module("game.dll", 0x20000)];
    let symbol =
        |name: &str| (name.to_lowercase() == "game-x64.main" || name == "game-x64.exe.main").then_some(0x10100);
    let context = Context { memory: &Nothing, modules: &modules, pointer_size: 8, symbol: &symbol };
    // The dash in the module's name is no minus.
    assert_eq!(context.eval("game-x64.main+4"), Ok(0x10104));
    assert_eq!(context.eval("game-x64.exe.main - 4"), Ok(0x100fc));
    assert_eq!(context.eval("game.dll+4"), Ok(0x20004));
    assert!(context.eval("game.nothing").is_err());
}

/// Its own name is in the PDB of the test program, and nowhere in its exports.
#[inline(never)]
#[unsafe(no_mangle)]
extern "C" fn named_by_debug_symbols_only() -> u32 {
    std::hint::black_box(83)
}

#[test]
fn names_come_from_exports_and_debug_symbols() {
    let process = Arc::new(Process::open(std::process::id()).unwrap());
    let modules = Arc::new(process.modules().unwrap());
    let own = modules[0].name.clone();
    let symbols = Symbols::new(process, true, modules, Default::default());

    let at = symbols.find("NTDLL.RtlAllocateHeap").unwrap();
    assert_eq!(symbols.at_start(at).as_deref(), Some("ntdll.RtlAllocateHeap"));
    // Inside, by the unwind tables.
    assert_eq!(symbols.name(at + 1).as_deref(), Some("ntdll.RtlAllocateHeap+1"));
    assert_eq!(symbols.find("ntdll!RtlAllocateHeap"), Some(at));
    assert_eq!(symbols.find("ntdll.NoSuchFunction"), None);

    let stem = own.strip_suffix(".exe").unwrap();
    // Asking by name waits for the file to be read.
    let found = symbols.find(&format!("{stem}.symbols::named_by_debug_symbols_only")).expect("no PDB beside the test");
    assert_eq!(found, named_by_debug_symbols_only as *const () as u64);
    assert_eq!(symbols.name(found), Some(format!("{stem}.symbols::named_by_debug_symbols_only")));
    assert_eq!(named_by_debug_symbols_only(), 83);
}
