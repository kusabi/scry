use scry_core::Memory;
use scry_core::patches::compare;

struct Loaded(u64, Vec<u8>);

impl Memory for Loaded {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let Some(at) = address.checked_sub(self.0) else { return false };
        self.1.get(at as usize..at as usize + out.len()).map(|b| out.copy_from_slice(b)).is_some()
    }
}

fn put(file: &mut [u8], at: usize, bytes: &[u8]) {
    file[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A 64-bit program with one code section at 0x1000 and a block of relocations.
fn program(code: &[u8; 0x100]) -> Vec<u8> {
    let mut file = vec![0; 0x500];
    put(&mut file, 0, b"MZ");
    put(&mut file, 0x3c, &0x40u32.to_le_bytes());
    put(&mut file, 0x40, b"PE\0\0");
    put(&mut file, 0x46, &2u16.to_le_bytes());
    put(&mut file, 0x54, &0xf0u16.to_le_bytes());
    put(&mut file, 0x58, &0x20bu16.to_le_bytes());
    put(&mut file, 0x70, &0x1_4000_0000u64.to_le_bytes());
    put(&mut file, 0xf0, &0x2000u32.to_le_bytes());
    put(&mut file, 0xf4, &12u32.to_le_bytes());
    let section = |file: &mut [u8], n: usize, size: u32, rva: u32, raw: u32, characteristics: u32| {
        let at = 0x148 + n * 40;
        put(file, at + 8, &size.to_le_bytes());
        put(file, at + 12, &rva.to_le_bytes());
        put(file, at + 16, &size.to_le_bytes());
        put(file, at + 20, &raw.to_le_bytes());
        put(file, at + 36, &characteristics.to_le_bytes());
    };
    section(&mut file, 0, 0x100, 0x1000, 0x200, 0x6000_0020);
    section(&mut file, 1, 0x10, 0x2000, 0x400, 0x4200_0040);
    put(&mut file, 0x200, code);
    put(&mut file, 0x400, &0x1000u32.to_le_bytes());
    put(&mut file, 0x404, &12u32.to_le_bytes());
    put(&mut file, 0x408, &(10u16 << 12 | 0x10).to_le_bytes());
    file
}

#[test]
fn only_what_changed_is_found_and_relocations_are_not() {
    let mut code = [0x90; 0x100];
    code[0x10..0x18].copy_from_slice(&0x1_4000_1234u64.to_le_bytes());
    let file = program(&code);
    let base = 0x7ff6_0000_0000u64;
    let mut memory = vec![0; 0x2000];
    memory[0x1000..0x1100].copy_from_slice(&code);
    memory[0x1010..0x1018].copy_from_slice(&(base + 0x1234).to_le_bytes());
    let none = compare(&Loaded(base, memory.clone()), &file, base, &|| false).unwrap();
    assert_eq!(none, []);

    memory[0x1040..0x1042].copy_from_slice(&[0xcc, 0xcc]);
    memory[0x1080] = 0xe9;
    let found = compare(&Loaded(base, memory), &file, base, &|| false).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        (found[0].address, found[0].original.clone(), found[0].now.clone()),
        (base + 0x1040, vec![0x90; 2], vec![0xcc; 2])
    );
    assert_eq!(found[1].address, base + 0x1080);
}

#[test]
fn something_else_is_refused() {
    assert!(compare(&Loaded(0, vec![]), b"not a program", 0, &|| false).is_err());
}
