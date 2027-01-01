//! Turns one line of assembly into bytes, in the way the original writes it: numbers are
//! hexadecimal, `[rax+rcx*4+10]`, `dword ptr [x]`, `(float)1.5`, `#100` for decimal.
//!
//! There is no table of our own: every encoding that iced knows for the mnemonic is tried
//! with the operands, and the shortest that fits wins.

use iced_x86::{Code, Encoder, EncodingKind, Instruction, OpCodeOperandKind as K, OpKind, Register};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Gives the value of anything that is not a register: numbers, labels, `"game.exe"+10`.
pub type Resolve<'a> = &'a dyn Fn(&str) -> Result<u64, String>;

#[derive(Clone, Debug)]
enum Operand {
    Register(Register),
    Memory(Place),
    Value(u64),
}

#[derive(Clone, Debug)]
struct Place {
    size: Option<usize>,
    segment: Register,
    base: Register,
    index: Register,
    scale: u32,
    offset: u64,
}

/// `min_len`: at least this long, where there is a choice. Lets a caller that places labels
/// come to an end: a jump that was long once stays long.
pub fn assemble(text: &str, at: u64, is_64: bool, min_len: usize, resolve: Resolve) -> Result<Vec<u8>, String> {
    let text = text.trim();
    let (mut name, mut rest) = split_word(text);
    let mut prefix = None;
    if matches!(name.as_str(), "rep" | "repe" | "repz" | "repne" | "repnz" | "lock") {
        prefix = Some(name);
        (name, rest) = split_word(rest);
    }
    let prefix_byte = prefix.as_deref().map(|p| match p {
        "lock" => 0xf0,
        "repne" | "repnz" => 0xf2,
        _ => 0xf3u8,
    });
    let implied = |o: &str| ["[rdi]", "[rsi]", "[edi]", "[esi]", "dx"].contains(&o.to_lowercase().as_str());
    if split_operands(rest).into_iter().all(implied)
        && let Some(bytes) = string_instruction(&name)
    {
        return Ok(prefix_byte.into_iter().chain(bytes.iter().copied()).collect());
    }
    if name == "nop" && !rest.is_empty() && !rest.contains('[') && register(rest).is_none() {
        let count = resolve(rest)?;
        return if count <= 4096 { Ok(vec![0x90; count as usize]) } else { Err("too many nops".into()) };
    }
    let (name, comparison) = match comparison(&name) {
        Some((plain, number)) => (plain, Some(number)),
        None => (name, None),
    };
    let name = usual_name(&name, is_64);
    let codes = codes().get(name).ok_or_else(|| format!("'{name}' is not an instruction"))?;
    let mut operands = Vec::new();
    for part in split_operands(rest) {
        // Nothing jumps to `st`, so that has to be a label.
        let label = (name.starts_with('j') || name == "call") && register(part).is_some_and(|r| !r.is_gpr());
        operands.push(if label { Operand::Value(resolve(part)?) } else { operand(part, is_64, resolve)? });
    }
    operands.extend(comparison.map(Operand::Value));

    let mut encoded = encode_all(codes, &operands, at, is_64, prefix_byte);
    if encoded.is_empty() && operands.len() == 2 {
        // `test eax,[x]` and `imul eax,10` are short for something the processor has.
        let other = match name {
            "test" | "xchg" => vec![operands[1].clone(), operands[0].clone()],
            "imul" => vec![operands[0].clone(), operands[0].clone(), operands[1].clone()],
            _ => Vec::new(),
        };
        encoded = encode_all(codes, &other, at, is_64, prefix_byte);
    }
    if let (true, true, [a, b]) = (encoded.is_empty(), name.starts_with('f'), &operands[..]) {
        // The top of the stack goes without saying.
        for (top, other) in [(a, b), (b, a)] {
            if matches!((top, other), (Operand::Register(Register::ST0), Operand::Memory(_))) {
                encoded = encode_all(codes, std::slice::from_ref(other), at, is_64, prefix_byte);
            }
        }
    }
    if let (true, true, [Operand::Register(r)]) = (encoded.is_empty(), name.starts_with('f'), &operands[..]) {
        let (top, other) = (Operand::Register(Register::ST0), Operand::Register(*r));
        for pair in [[top.clone(), other.clone()], [other, top]] {
            encoded.extend(encode_all(codes, &pair, at, is_64, prefix_byte));
        }
    }
    if encoded.is_empty() && operands.is_empty() && name.starts_with('f') {
        let stack = [Operand::Register(Register::ST1), Operand::Register(Register::ST0)];
        encoded = encode_all(codes, &stack, at, is_64, prefix_byte);
    }
    if let (true, [Operand::Value(target)]) = (is_64, &operands[..]) {
        // Beyond 2 GB there is no direct way.
        let far = match name {
            "jmp" => Some(vec![0xff, 0x25, 0, 0, 0, 0]),
            "call" => Some(vec![0xff, 0x15, 2, 0, 0, 0, 0xeb, 8]),
            _ => None,
        };
        encoded.extend(far.map(|mut bytes| {
            bytes.extend(target.to_le_bytes());
            (9, bytes)
        }));
    }
    let long_enough = encoded.iter().filter(|e| e.1.len() >= min_len).min_by_key(|e| (e.0, e.1.len()));
    match long_enough.or(encoded.iter().min_by_key(|e| (e.0, e.1.len()))) {
        Some((_, bytes)) => Ok(bytes.clone()),
        None => Err(format!("'{text}' does not exist in {} bit code, or reaches too far", if is_64 { 64 } else { 32 })),
    }
}

fn split_word(text: &str) -> (String, &str) {
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (text[..end].to_lowercase(), text[end..].trim())
}

/// Cuts at commas that are not inside brackets or quotes.
pub fn split_operands(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut from) = (0, None, 0);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '(') => depth += 1,
            (None, ']' | ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(text[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    if !text[from..].trim().is_empty() || !out.is_empty() {
        out.push(text[from..].trim());
    }
    out
}

fn string_instruction(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "movsb" => &[0xa4],
        "movsw" => &[0x66, 0xa5],
        "movsd" => &[0xa5],
        "movsq" => &[0x48, 0xa5],
        "cmpsb" => &[0xa6],
        "cmpsw" => &[0x66, 0xa7],
        "cmpsd" => &[0xa7],
        "cmpsq" => &[0x48, 0xa7],
        "stosb" => &[0xaa],
        "stosw" => &[0x66, 0xab],
        "stosd" => &[0xab],
        "stosq" => &[0x48, 0xab],
        "lodsb" => &[0xac],
        "lodsw" => &[0x66, 0xad],
        "lodsd" => &[0xad],
        "lodsq" => &[0x48, 0xad],
        "insb" => &[0x6c],
        "insd" => &[0x6d],
        "outsb" => &[0x6e],
        "outsd" => &[0x6f],
        "xlat" | "xlatb" => &[0xd7],
        "scasb" => &[0xae],
        "scasw" => &[0x66, 0xaf],
        "scasd" => &[0xaf],
        "scasq" => &[0x48, 0xaf],
        _ => return None,
    })
}

/// `cmpltss` is `cmpss` with a number at the end.
fn comparison(name: &str) -> Option<(String, u64)> {
    let (v, rest) = match name.strip_prefix("vcmp") {
        Some(rest) => ("v", rest),
        None => ("", name.strip_prefix("cmp")?),
    };
    let kind = ["ss", "sd", "ps", "pd"].into_iter().find(|k| rest.ends_with(k))?;
    let which = rest.strip_suffix(kind)?;
    let number = ["eq", "lt", "le", "unord", "neq", "nlt", "nle", "ord"].iter().position(|n| *n == which)?;
    Some((format!("{v}cmp{kind}"), number as u64))
}

/// Several names mean the same instruction. iced knows one of them.
fn usual_name(name: &str, is_64: bool) -> &str {
    let same = |rest: &str| -> Option<&'static str> {
        Some(match rest {
            "z" => "e",
            "nz" => "ne",
            "c" | "nae" => "b",
            "nc" | "nb" => "ae",
            "na" => "be",
            "nbe" => "a",
            "nge" => "l",
            "nl" => "ge",
            "ng" => "le",
            "nle" => "g",
            "pe" => "p",
            "po" => "np",
            _ => return None,
        })
    };
    for (family, names) in families() {
        if let Some(usual) = name.strip_prefix(family).and_then(same) {
            return names[usual];
        }
    }
    match (name, is_64) {
        ("pushf", true) => "pushfq",
        ("popf", true) => "popfq",
        ("pushf", false) => "pushfd",
        ("popf", false) => "popfd",
        ("retn", _) => "ret",
        ("sal", _) => "shl",
        ("movabs", _) => "mov",
        ("fwait", _) => "wait",
        _ => name,
    }
}

fn families() -> &'static [(&'static str, HashMap<&'static str, &'static str>); 3] {
    static ALL: OnceLock<[(&str, HashMap<&str, &str>); 3]> = OnceLock::new();
    ALL.get_or_init(|| {
        ["cmov", "set", "j"].map(|family| {
            let names = ["e", "ne", "b", "ae", "be", "a", "l", "ge", "le", "g", "p", "np"];
            (family, names.map(|n| (n, &*String::leak(format!("{family}{n}")))).into())
        })
    })
}

fn codes() -> &'static HashMap<String, Vec<Code>> {
    static CODES: OnceLock<HashMap<String, Vec<Code>>> = OnceLock::new();
    CODES.get_or_init(|| {
        let mut out: HashMap<String, Vec<Code>> = HashMap::new();
        for code in Code::values() {
            let op = code.op_code();
            if op.is_instruction() && matches!(op.encoding(), EncodingKind::Legacy | EncodingKind::VEX) {
                out.entry(format!("{:?}", code.mnemonic()).to_lowercase()).or_default().push(code);
            }
        }
        out
    })
}

pub fn register(name: &str) -> Option<Register> {
    static NAMES: OnceLock<HashMap<String, Register>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut out: HashMap<String, Register> = Register::values()
            .filter(|r| {
                r.is_gpr()
                    || r.is_vector_register()
                    || r.is_segment_register()
                    || r.is_st()
                    || r.is_mm()
                    || r.is_cr()
                    || r.is_dr()
            })
            .map(|r| (format!("{r:?}").to_lowercase(), r))
            .collect();
        for n in 0..8u32 {
            out.insert(format!("st({n})"), Register::ST0 + n);
        }
        out.insert("st".into(), Register::ST0);
        for n in 8..16u32 {
            // Both ways to write the lowest byte.
            out.insert(format!("r{n}b"), Register::R8L + (n - 8));
            out.insert(format!("r{n}l"), Register::R8L + (n - 8));
        }
        out
    });
    names.get(&name.trim().to_lowercase()).copied()
}

fn operand(text: &str, is_64: bool, resolve: Resolve) -> Result<Operand, String> {
    let mut rest = text.trim();
    if let Some(register) = register(rest) {
        return Ok(Operand::Register(register));
    }
    let mut size = None;
    loop {
        let end = rest.find(|c: char| c.is_whitespace() || c == '[').unwrap_or(rest.len());
        let known = match rest[..end].to_lowercase().as_str() {
            "byte" => Some(1),
            "word" => Some(2),
            "dword" => Some(4),
            "fword" => Some(6),
            "qword" => Some(8),
            "tbyte" | "tword" => Some(10),
            "xmmword" | "oword" | "dqword" => Some(16),
            "ymmword" => Some(32),
            // Which jump is short works itself out.
            "ptr" | "short" | "near" | "long" | "far" => size,
            _ => break,
        };
        // A label may have such a name.
        if rest[end..].trim().is_empty() {
            break;
        }
        size = known;
        rest = rest[end..].trim_start();
    }
    let mut segment = Register::None;
    let mut take_segment = |text: &mut &str| {
        if let Some((name, after)) = text.split_once(':')
            && let Some(r) = register(name).filter(|r| r.is_segment_register())
        {
            segment = r;
            *text = after.trim();
        }
    };
    take_segment(&mut rest);
    // Only when the first bracket closes at the end: `[a]+4` is a number, not a place.
    let Some(mut inner) = whole_brackets(rest) else { return Ok(Operand::Value(resolve(rest)?)) };
    take_segment(&mut inner);

    let mut place = Place { size, segment, base: Register::None, index: Register::None, scale: 1, offset: 0 };
    let mut numbers = String::new();
    for (minus, term) in terms(inner) {
        let scaled = term.split_once('*').and_then(|(a, b)| {
            let (r, n) = register(a).map(|r| (r, b)).or(register(b).map(|r| (r, a)))?;
            Some((r, n.trim().parse::<u32>().ok().filter(|n| matches!(n, 1 | 2 | 4 | 8))))
        });
        let (register, scale) = match (register(term), scaled) {
            (Some(r), _) => (r, 1),
            (None, Some((r, Some(scale)))) => (r, scale),
            (None, Some(_)) => return Err(format!("'{term}': only 1, 2, 4 and 8 can multiply a register")),
            (None, None) => {
                numbers.push(if minus { '-' } else { '+' });
                numbers.push_str(term);
                continue;
            }
        };
        let fits = if is_64 { register.is_gpr32() || register.is_gpr64() } else { register.is_gpr32() };
        if minus || !fits {
            return Err(format!("'{term}' cannot be part of an address"));
        }
        if scale == 1 && place.base == Register::None {
            place.base = register;
        } else if place.index == Register::None {
            (place.index, place.scale) = (register, scale);
        } else if scale == 1 && place.scale == 1 && place.base == Register::None {
            place.base = register;
        } else {
            return Err(format!("too many registers in '{text}'"));
        }
    }
    if place.base != Register::None && place.index != Register::None && place.base.size() != place.index.size() {
        return Err(format!("the registers in '{text}' differ in size"));
    }
    // The stack pointer cannot be the one that is multiplied.
    if matches!(place.index, Register::RSP | Register::ESP) && place.scale == 1 {
        std::mem::swap(&mut place.base, &mut place.index);
    }
    let numbers = numbers.strip_prefix('+').unwrap_or(&numbers);
    if !numbers.is_empty() {
        place.offset = resolve(numbers)?;
    }
    Ok(Operand::Memory(place))
}

fn whole_brackets(text: &str) -> Option<&str> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return (c == ']' && i + 1 == text.len()).then(|| text[1..i].trim());
        }
    }
    None
}

/// What is added and subtracted, with whether it is subtracted.
fn terms(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut from, mut minus) = (0, false, 0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            '+' | '-' if depth == 0 && !quoted => {
                if !text[from..i].trim().is_empty() {
                    out.push((minus, text[from..i].trim()));
                    minus = false;
                }
                minus ^= c == '-';
                from = i + 1;
            }
            _ => {}
        }
    }
    if !text[from..].trim().is_empty() {
        out.push((minus, text[from..].trim()));
    }
    out
}

/// Each encoding that fits, with how unlikely it is to be meant.
fn encode_all(codes: &[Code], operands: &[Operand], at: u64, is_64: bool, prefix: Option<u8>) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    for &code in codes {
        let op = code.op_code();
        if op.op_count() as usize != operands.len() || !(if is_64 { op.mode64() } else { op.mode32() }) {
            continue;
        }
        // A fixed address: counted from here if possible, else as it is.
        for relative in [true, false] {
            let fixed = operands
                .iter()
                .any(|o| matches!(o, Operand::Memory(p) if p.base == Register::None && p.index == Register::None));
            if relative && !(fixed && is_64) {
                continue;
            }
            let mut i = Instruction::default();
            i.set_code(code);
            let kinds = op.op_kinds();
            if !operands.iter().zip(kinds).enumerate().all(|(n, (o, k))| put(&mut i, n as u32, *k, o, is_64, relative))
            {
                continue;
            }
            match prefix {
                Some(0xf0) if op.can_use_lock_prefix() => i.set_has_lock_prefix(true),
                Some(0xf2) => i.set_has_repne_prefix(true),
                Some(0xf3) => i.set_has_rep_prefix(true),
                Some(_) => continue,
                None => {}
            }
            let mut doubt = 0;
            if let Some(place) = operands.iter().find_map(|o| if let Operand::Memory(p) = o { Some(p) } else { None }) {
                let needs = op.memory_size().size();
                match place.size {
                    Some(size) if needs != 0 && size != needs => continue,
                    Some(_) => {}
                    // Without a size the original means four bytes, where that exists.
                    None => {
                        doubt = match needs {
                            0 | 4 => 0,
                            8 => 1,
                            1 => 2,
                            2 => 3,
                            _ => 4,
                        }
                    }
                }
            }
            let mut encoder = Encoder::new(if is_64 { 64 } else { 32 });
            if encoder.encode(&i, at).is_ok() {
                out.push((doubt, encoder.take_buffer()));
                break;
            }
        }
    }
    out
}

/// Fills one operand in. False when it is not of this kind.
fn put(i: &mut Instruction, n: u32, kind: K, operand: &Operand, is_64: bool, relative: bool) -> bool {
    match operand {
        Operand::Register(r) => {
            let fits = match kind {
                K::r8_or_mem | K::r8_reg | K::r8_opcode => r.is_gpr8(),
                K::r16_or_mem | K::r16_reg | K::r16_reg_mem | K::r16_rm | K::r16_opcode => r.is_gpr16(),
                K::r32_or_mem | K::r32_reg | K::r32_reg_mem | K::r32_rm | K::r32_opcode | K::r32_vvvv => r.is_gpr32(),
                K::r64_or_mem | K::r64_reg | K::r64_reg_mem | K::r64_rm | K::r64_opcode | K::r64_vvvv => r.is_gpr64(),
                K::xmm_or_mem | K::xmm_reg | K::xmm_rm | K::xmm_vvvv | K::xmm_is4 | K::xmm_is5 => r.is_xmm(),
                K::ymm_or_mem | K::ymm_reg | K::ymm_rm | K::ymm_vvvv | K::ymm_is4 | K::ymm_is5 => r.is_ymm(),
                K::mm_or_mem | K::mm_reg | K::mm_rm => r.is_mm(),
                K::seg_reg => r.is_segment_register(),
                K::cr_reg => r.is_cr(),
                K::dr_reg => r.is_dr(),
                K::sti_opcode => r.is_st(),
                K::st0 => *r == Register::ST0,
                K::al => *r == Register::AL,
                K::cl => *r == Register::CL,
                K::ax => *r == Register::AX,
                K::dx => *r == Register::DX,
                K::eax => *r == Register::EAX,
                K::rax => *r == Register::RAX,
                K::cs => *r == Register::CS,
                K::ds => *r == Register::DS,
                K::es => *r == Register::ES,
                K::fs => *r == Register::FS,
                K::gs => *r == Register::GS,
                K::ss => *r == Register::SS,
                _ => false,
            };
            if fits {
                i.set_op_kind(n, OpKind::Register);
                i.set_op_register(n, *r);
            }
            fits
        }
        Operand::Memory(p) => {
            let general = matches!(
                kind,
                K::mem
                    | K::r8_or_mem
                    | K::r16_or_mem
                    | K::r32_or_mem
                    | K::r64_or_mem
                    | K::xmm_or_mem
                    | K::ymm_or_mem
                    | K::mm_or_mem
            );
            let fixed = p.base == Register::None && p.index == Register::None;
            if !(general || kind == K::mem_offs && fixed && !relative) {
                return false;
            }
            i.set_op_kind(n, OpKind::Memory);
            i.set_segment_prefix(p.segment);
            i.set_memory_index(p.index);
            i.set_memory_index_scale(p.scale);
            i.set_memory_displacement64(p.offset);
            if fixed && relative {
                // Thread data at gs:[60] is not anywhere near.
                if p.segment != Register::None {
                    return false;
                }
                i.set_memory_base(Register::RIP);
                i.set_memory_displ_size(8);
                return true;
            }
            i.set_memory_base(p.base);
            let wide = kind == K::mem_offs && is_64;
            i.set_memory_displ_size(match p.offset {
                _ if wide => 8,
                _ if fixed && is_64 => 8,
                _ if fixed => 4,
                0 => 0,
                _ => 1,
            });
            let small = i32::try_from(p.offset as i64).is_ok();
            // In 32 bit code an address may have its highest bit set.
            wide || small || (!is_64 && p.offset <= u32::MAX as u64)
        }
        Operand::Value(v) => value(i, n, kind, *v, is_64),
    }
}

fn value(i: &mut Instruction, n: u32, kind: K, v: u64, is_64: bool) -> bool {
    let signed = v as i64;
    // The value as a number of so many bits, given as positive or negative.
    let within = |bits: u32| v >> bits == 0 || signed >= -(1i64 << (bits - 1)) && signed < 0;
    let is_i8 = |x: i64| i8::try_from(x).is_ok();
    match kind {
        K::imm8 if within(8) => {
            // `enter` and the like have two; the second has a field of its own.
            let second = (0..n).any(|m| i.op_kind(m) == OpKind::Immediate8 || i.op_kind(m) == OpKind::Immediate16);
            i.set_op_kind(n, if second { OpKind::Immediate8_2nd } else { OpKind::Immediate8 });
            if second { i.set_immediate8_2nd(v as u8) } else { i.set_immediate8(v as u8) }
        }
        K::imm8_const_1 if v == 1 => {
            i.set_op_kind(n, OpKind::Immediate8);
            i.set_immediate8(1);
        }
        K::imm8sex16 if within(16) && is_i8(v as i16 as i64) => {
            i.set_op_kind(n, OpKind::Immediate8to16);
            i.set_immediate8to16(v as i16);
        }
        K::imm8sex32 if within(32) && is_i8(v as i32 as i64) => {
            i.set_op_kind(n, OpKind::Immediate8to32);
            i.set_immediate8to32(v as i32);
        }
        K::imm8sex64 if is_i8(signed) => {
            i.set_op_kind(n, OpKind::Immediate8to64);
            i.set_immediate8to64(signed);
        }
        K::imm16 if within(16) => {
            i.set_op_kind(n, OpKind::Immediate16);
            i.set_immediate16(v as u16);
        }
        K::imm32 if within(32) => {
            i.set_op_kind(n, OpKind::Immediate32);
            i.set_immediate32(v as u32);
        }
        K::imm32sex64 if i32::try_from(signed).is_ok() => {
            i.set_op_kind(n, OpKind::Immediate32to64);
            i.set_immediate32to64(signed);
        }
        K::imm64 => {
            i.set_op_kind(n, OpKind::Immediate64);
            i.set_immediate64(v);
        }
        K::br64_1 | K::br64_4 if is_64 => {
            i.set_op_kind(n, OpKind::NearBranch64);
            i.set_near_branch64(v);
        }
        K::br32_1 | K::br32_4 if !is_64 && v >> 32 == 0 => {
            i.set_op_kind(n, OpKind::NearBranch32);
            i.set_near_branch32(v as u32);
        }
        _ => return false,
    }
    true
}

/// Numbers that are not plain hexadecimal: `(float)1.5`, `(double)2`, `(int)100`, `#100`.
pub fn literal(text: &str) -> Option<Result<u64, String>> {
    let text = text.trim();
    let lower = text.to_lowercase();
    let bad = |_| format!("'{text}' is not a number");
    let float = |t: &str| t.trim().parse::<f64>().map_err(|e| bad(e.to_string()));
    if let Some(rest) = lower.strip_prefix("(float)") {
        return Some(float(rest).map(|v| (v as f32).to_bits() as u64));
    }
    if let Some(rest) = lower.strip_prefix("(double)") {
        return Some(float(rest).map(f64::to_bits));
    }
    let rest = lower.strip_prefix("(int)").or(lower.strip_prefix('#'))?;
    Some(rest.trim().parse::<i64>().map(|v| v as u64).map_err(|e| bad(e.to_string())))
}
