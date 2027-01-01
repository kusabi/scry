use scry_core::asm::{assemble, literal};
use scry_core::code::Disassembler;
use scry_core::process::Process;

fn number(text: &str) -> Result<u64, String> {
    if let Some(value) = literal(text) {
        return value;
    }
    let (minus, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let value = u64::from_str_radix(digits.trim(), 16).map_err(|_| format!("'{text}' is unknown"))?;
    Ok(if minus { value.wrapping_neg() } else { value })
}

fn hex(text: &str, is_64: bool) -> String {
    let bytes = assemble(text, 0x140001000, is_64, 0, &number).unwrap_or_else(|e| panic!("{text}: {e}"));
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

#[test]
fn known_instructions() {
    for (text, bytes) in [
        ("mov eax,1", "B8 01 00 00 00"),
        ("mov rax,10", "48 C7 C0 10 00 00 00"),
        ("mov rax,123456789AB", "48 B8 AB 89 67 45 23 01 00 00"),
        ("mov [rdx],00000000", "C7 02 00 00 00 00"),
        ("mov byte ptr [rdx+4],5", "C6 42 04 05"),
        ("mov [rbx+10],(float)1.5", "C7 43 10 00 00 C0 3F"),
        ("mov ecx,#100", "B9 64 00 00 00"),
        ("cmp [rcx+000000B0],r15d", "44 39 B9 B0 00 00 00"),
        ("movss xmm0,[rax+rcx*4+08]", "F3 0F 10 44 88 08"),
        ("mov rax,gs:[60]", "65 48 8B 04 25 60 00 00 00"),
        ("mov rax,[140002000]", "48 8B 05 F9 0F 00 00"),
        ("jmp 140001010", "EB 0E"),
        ("jz 140002000", "0F 84 FA 0F 00 00"),
        ("jmp 7FF000000000", "FF 25 00 00 00 00 00 00 00 00 F0 7F 00 00"),
        ("nop 3", "90 90 90"),
        ("pushf", "9C"),
        ("repe movsb", "F3 A4"),
        ("lock inc [rax]", "F0 FF 00"),
        ("push [rax]", "FF 30"),
        ("inc word ptr [rax]", "66 FF 00"),
        ("fld dword ptr [rax]", "D9 00"),
        ("fstp [rsp+8]", "D9 5C 24 08"),
        ("faddp", "DE C1"),
        ("sub rsp,28", "48 83 EC 28"),
        ("add eax,FFFFFFFF", "83 C0 FF"),
        ("test eax,[rcx]", "85 01"),
        ("imul eax,10", "6B C0 10"),
        ("lea rcx,[rsp+rax]", "48 8D 0C 04"),
        ("movzx eax,byte ptr [rax+rax]", "0F B6 04 00"),
        ("cvtsi2ss xmm0,[rax]", "F3 0F 2A 00"),
        ("shl eax,1", "D1 E0"),
        ("setnz al", "0F 95 C0"),
    ] {
        assert_eq!(hex(text, true), bytes, "{text}");
    }
    assert_eq!(hex("mov eax,[80001000]", false), "A1 00 10 00 80");
    assert_eq!(hex("pushad", false), "60");
    assert_eq!(hex("inc eax", false), "40");
    for wrong in ["mov eax,rbx", "foo eax", "mov [rax*3],1", "movss xmm0,qword ptr [rax]", "inc eax,2"] {
        assert!(assemble(wrong, 0x1000, true, 0, &number).is_err(), "{wrong}");
    }
}

/// All we can disassemble in some real code has to come back as the same instruction.
#[test]
fn real_code_survives_a_round_trip() {
    let process = Process::open(std::process::id()).unwrap();
    let modules = process.modules().unwrap();
    let (mut seen, mut wrong) = (std::collections::HashMap::<String, usize>::new(), Vec::new());
    for name in ["ntdll.dll", "ucrtbase.dll", "kernelbase.dll"] {
        let Some(module) = modules.iter().find(|m| m.name.eq_ignore_ascii_case(name)) else { continue };
        let mut disassembler = Disassembler::new(true, Default::default());
        let count = 120_000;
        for line in disassembler.lines(&process, module.base + 0x1000, count) {
            let text = line.text();
            let mnemonic = text.split(' ').next().unwrap().to_string();
            // Enough of each kind, or this takes minutes.
            let n = seen.entry(mnemonic.clone()).or_default();
            *n += 1;
            if *n > 400
                || mnemonic == "db"
                || text.starts_with("ret far")
                || text.starts_with("rep ret")
                || text.starts_with("xlat")
                || line.bytes == [0xdf, 0xd6]
            {
                continue;
            }
            let again = assemble(&text, line.address, true, 0, &number);
            let back = again.as_ref().ok().map(|bytes| {
                let copy = Copy(line.address, bytes.clone());
                disassembler.lines(&copy, line.address, 1).first().map(|l| l.text()).unwrap_or_default()
            });
            if back.as_ref() != Some(&text) {
                wrong.push(format!("{text} ({:02X?}) became {back:?} {:02X?}", line.bytes, again));
            }
        }
    }
    let tried: usize = seen.values().map(|n| (*n).min(400)).sum();
    println!("{tried} instructions of {} kinds, {} wrong", seen.len(), wrong.len());
    let mut kinds: Vec<_> = wrong.iter().map(|w| w.split(' ').next().unwrap().to_string()).collect();
    kinds.sort();
    kinds.dedup();
    assert!(wrong.is_empty(), "{kinds:?}\n{}", wrong.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
}

struct Copy(u64, Vec<u8>);

impl scry_core::Memory for Copy {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let from = (address - self.0) as usize;
        match self.1.get(from..from + buffer.len()) {
            Some(bytes) => {
                buffer.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }

    fn read_parts(&self, address: u64, buffer: &mut [u8]) -> Vec<std::ops::Range<usize>> {
        let from = (address - self.0) as usize;
        let len = self.1.len().saturating_sub(from).min(buffer.len());
        buffer[..len].copy_from_slice(&self.1[from..from + len]);
        std::iter::once(len..buffer.len()).filter(|r| !r.is_empty()).collect()
    }
}
