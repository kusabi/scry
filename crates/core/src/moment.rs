//! What a thread was doing at one moment: its registers and stack, and what they say about the
//! instruction it had just carried out.

use crate::Memory;
use crate::code::{MemoryUse, memory_uses};
use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, MemorySize, Mnemonic, OpAccess, OpKind,
    Register, UsedMemory,
};
use std::time::Instant;

/// A register for numbers with a fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatRegister {
    Xmm(usize),
    /// Counted from the top of their stack, as in [`Moment::old_floats`].
    St(usize),
}

impl FloatRegister {
    pub fn name(self) -> String {
        match self {
            FloatRegister::Xmm(i) => format!("XMM{i}"),
            FloatRegister::St(i) => format!("ST{i}"),
        }
    }

    /// Where it is in the 512 bytes of fxsave, and how long it is.
    pub(crate) fn place(self) -> std::ops::Range<usize> {
        match self {
            FloatRegister::Xmm(i) => 160 + 16 * i..176 + 16 * i,
            FloatRegister::St(i) => 32 + 16 * i..42 + 16 * i,
        }
    }
}

/// Taken right after the instruction, when what it changed has its new value already, unless `is_before`.
#[derive(Clone, Debug)]
pub struct Moment {
    pub ip: u64,
    /// In the processor's own order, see [`register_name`]. A 32-bit game has only the first eight.
    pub registers: [u64; 16],
    /// The xmm registers.
    pub vectors: [[u8; 16]; 16],
    /// ST0 to ST7, those that hold something. Old 32-bit games calculate with them.
    pub old_floats: [Option<[u8; 10]>; 8],
    pub flags: u32,
    /// How the xmm registers round, and what went wrong with them.
    pub mxcsr: u32,
    /// In the order of [`SEGMENTS`].
    pub segments: [u16; 6],
    pub thread: u32,
    pub at: Instant,
    /// Taken right before the instruction.
    pub is_before: bool,
    /// From `stack_at` on.
    pub stack: Vec<u8>,
}

const NAMES: [&str; 16] =
    ["AX", "CX", "DX", "BX", "SP", "BP", "SI", "DI", "R8", "R9", "R10", "R11", "R12", "R13", "R14", "R15"];

pub fn register_name(index: usize, is_64: bool) -> String {
    match index {
        8.. => NAMES[index].into(),
        _ => format!("{}{}", if is_64 { 'R' } else { 'E' }, NAMES[index]),
    }
}

impl Moment {
    pub fn new(thread: u32) -> Moment {
        Moment {
            ip: 0,
            registers: [0; 16],
            vectors: [[0; 16]; 16],
            old_floats: [None; 8],
            flags: 0,
            mxcsr: 0,
            segments: [0; 6],
            thread,
            at: Instant::now(),
            is_before: false,
            stack: Vec::new(),
        }
    }

    /// All float registers, from the 512 bytes that the processor's fxsave writes.
    pub fn set_floats(&mut self, raw: &[u8]) {
        for (to, from) in self.vectors.iter_mut().zip(raw[160..416].as_chunks::<16>().0) {
            *to = *from;
        }
        self.mxcsr = u32::from_le_bytes(raw[24..28].try_into().unwrap());
        // Which hold something goes by their real places, their values from the top on.
        let (top, filled) = (raw[3] >> 3 & 7, raw[4]);
        for (i, float) in self.old_floats.iter_mut().enumerate() {
            let at = 32 + 16 * i;
            let is_filled = filled >> ((top as usize + i) & 7) & 1 == 1;
            *float = is_filled.then(|| raw[at..at + 10].try_into().unwrap());
        }
    }

    /// Of an ST register only the first 10 bytes count.
    pub(crate) fn set_float(&mut self, register: FloatRegister, value: [u8; 16]) {
        match register {
            FloatRegister::Xmm(i) => self.vectors[i] = value,
            FloatRegister::St(i) => self.old_floats[i] = value.first_chunk().copied(),
        }
    }

    pub fn stack_at(&self) -> u64 {
        self.registers[4]
    }

    /// The values on the stack, the latest first.
    pub fn slots(&self, pointer_size: usize) -> impl Iterator<Item = u64> {
        self.stack.chunks_exact(pointer_size).map(|b| {
            let mut raw = [0; 8];
            raw[..b.len()].copy_from_slice(b);
            u64::from_le_bytes(raw)
        })
    }
}

/// How an instruction uses a register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Use {
    pub reads: bool,
    /// Its value from before is gone.
    pub writes: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meaning {
    pub registers: [Use; 16],
    pub vectors: [Use; 16],
    /// Whether the xmm registers hold numbers of 8 bytes, not 4.
    pub is_double: bool,
    /// What it did, with the number: "Subtracted 2".
    pub words: Option<String>,
}

pub(crate) fn decode(memory: &dyn Memory, address: u64, is_64: bool) -> Option<Instruction> {
    let mut bytes = [0; 15];
    let failed = memory.read_parts(address, &mut bytes);
    let len = failed.first().map_or(bytes.len(), |f| f.start);
    let i = Decoder::with_ip(if is_64 { 64 } else { 32 }, &bytes[..len], address, DecoderOptions::NONE).decode();
    (!i.is_invalid()).then_some(i)
}

/// What the instruction at `address` did, for a moment right after or before it.
pub fn explain(memory: &dyn Memory, address: u64, is_64: bool, moment: &Moment) -> Option<Meaning> {
    let i = decode(memory, address, is_64)?;
    let mut out = Meaning { is_double: is_double(i.memory_size()), ..Default::default() };
    for used in InstructionInfoFactory::new().info(&i).used_registers() {
        use OpAccess as A;
        let r = used.register();
        let place = match () {
            _ if r.is_gpr() => &mut out.registers[number(r)],
            _ if r.is_xmm() && r.number() < 16 => &mut out.vectors[r.number()],
            _ => continue,
        };
        let access = used.access();
        place.reads |= matches!(access, A::Read | A::CondRead | A::ReadWrite | A::ReadCondWrite);
        place.writes |= matches!(access, A::Write | A::CondWrite | A::ReadWrite | A::ReadCondWrite);
    }
    out.words = words(&i, &out, moment);
    Some(out)
}

fn is_double(size: MemorySize) -> bool {
    use MemorySize as M;
    matches!(size, M::Float64 | M::Packed128_Float64 | M::Packed256_Float64)
}

/// Which register it is part of: 0 for al, ah, ax, eax and rax.
fn number(r: Register) -> usize {
    r.full_register().number()
}

fn words(i: &Instruction, uses: &Meaning, moment: &Moment) -> Option<String> {
    let size = i.memory_size().size();
    let is_memory = |op| i.op_count() > op && i.op_kind(op) == OpKind::Memory;
    // Before the instruction all is there but what it is going to make. After it, what it changed is gone.
    let is_there = |r: Use, made: bool| if moment.is_before { !made } else { made || !r.writes };
    // The value of the other side, as it was when the instruction used or made it.
    let value = |op: u32, made: bool| -> Option<String> {
        if i.op_kind(op) != OpKind::Register {
            return i.try_immediate(op).ok().map(|v| number_text(v, size));
        }
        let r = i.op_register(op);
        if r.is_xmm() && r.number() < 16 {
            if !is_there(uses.vectors[r.number()], made) {
                return None;
            }
            let v = &moment.vectors[r.number()];
            return match i.memory_size() {
                MemorySize::Float32 => Some(float_text(f32::from_le_bytes(v[..4].try_into().unwrap()) as f64)),
                MemorySize::Float64 => Some(float_text(f64::from_le_bytes(v[..8].try_into().unwrap()))),
                _ => None,
            };
        }
        if !r.is_gpr() || !is_there(uses.registers[number(r)], made) {
            return None;
        }
        let is_high = matches!(r, Register::AH | Register::BH | Register::CH | Register::DH);
        Some(number_text(moment.registers[number(r)] >> if is_high { 8 } else { 0 }, size))
    };
    use Mnemonic as M;
    if is_memory(0) {
        let verb = match i.mnemonic() {
            M::Inc => return Some("Added 1".into()),
            M::Dec => return Some("Subtracted 1".into()),
            M::Mov | M::Movss | M::Movsd | M::Vmovss | M::Vmovsd => "Wrote",
            M::Add => "Added",
            M::Sub => "Subtracted",
            M::Cmp => "Compared it with",
            _ => return None,
        };
        return Some(format!("{verb} {}", value(1, false)?));
    }
    if is_memory(1) && i.op_kind(0) == OpKind::Register {
        let (verb, made) = match i.mnemonic() {
            M::Mov | M::Movzx | M::Movsx | M::Movsxd | M::Movss | M::Movsd | M::Vmovss | M::Vmovsd => ("Read", true),
            M::Cmp | M::Comiss | M::Comisd | M::Ucomiss | M::Ucomisd => ("Compared it with", false),
            _ => return None,
        };
        return Some(format!("{verb} {}", value(0, made)?));
    }
    None
}

pub(crate) fn number_text(raw: u64, size: usize) -> String {
    let shift = 64 - 8 * size.clamp(1, 8) as u32;
    let value = ((raw << shift) as i64) >> shift;
    // Most likely an address.
    if value.unsigned_abs() >> 32 != 0 { format!("{value:X}") } else { value.to_string() }
}

pub fn float_text(value: f64) -> String {
    match value.abs() {
        0.0 => "0".into(),
        a if (0.001..1e9).contains(&a) => {
            let text = format!("{value:.3}");
            text.trim_end_matches('0').trim_end_matches('.').into()
        }
        _ => format!("{value:.3e}"),
    }
}

/// Bit, name, meaning, and more about it.
pub const FLAGS: [(u32, &str, &str, &str); 7] = [
    (6, "ZF", "Zero: 0, or equal", "The last result was 0, or what was compared is equal"),
    (7, "SF", "Sign: below 0", "The last result was below 0"),
    (0, "CF", "Carry: did not fit", "The last result did not fit, read as a number without a sign"),
    (11, "OF", "Overflow: did not fit", "The last result did not fit, read as a number with a sign"),
    (2, "PF", "Parity: even bits", "An even number of bits is set, or a float that was compared is not a number"),
    (4, "AF", "Adjust: half a carry", "The last result had a carry out of its lowest four bits"),
    (10, "DF", "Direction: backwards", "Instructions that copy or search go from high to low addresses"),
];

pub const SEGMENTS: [&str; 6] = ["CS", "DS", "ES", "FS", "GS", "SS"];

/// A value from a register or the stack, read as a number of some kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub kind: &'static str,
    pub text: String,
}

/// All the numbers that a value may well be, the likeliest first. None for 0.
pub fn readings(value: u64, size: usize) -> Vec<Reading> {
    let mut out = Vec::new();
    let mut add = |kind, text| out.push(Reading { kind, text });
    let is_likely = |f: f64| (0.001..1e7).contains(&f.abs());
    let (low, high) = (value as u32, (value >> 32) as u32);
    let (a, b) = (f32::from_bits(low) as f64, f32::from_bits(high) as f64);
    if high == 0 && value != 0 {
        if is_likely(a) {
            add("float", float_text(a));
        }
        // Few numbers without a sign are that big, many with one are just below 0.
        let signed = low as i32;
        add("4 bytes", if signed > -0x1000_0000 { signed.to_string() } else { low.to_string() });
    } else if size == 8 && high != 0 {
        let signed = value as i64;
        // Two values side by side, unless all of it makes a better one.
        if low != 0 && is_likely(a) && is_likely(b) {
            add("2 floats", format!("{}, {}", float_text(a), float_text(b)));
        } else if is_likely(f64::from_bits(value)) {
            add("double", float_text(f64::from_bits(value)));
        } else if low < 0x10000 && high < 0x10000 {
            add("2 x 4 bytes", format!("{low}, {high}"));
        } else if (-0x8000_0000..0).contains(&signed) {
            add("8 bytes", signed.to_string());
        }
    }
    out
}

/// A number of 10 bytes, as the old float registers hold it.
pub fn long_float(raw: &[u8; 10]) -> f64 {
    let mantissa = u64::from_le_bytes(raw[..8].try_into().unwrap()) as f64;
    let top = u16::from_le_bytes([raw[8], raw[9]]);
    let sign = if top >> 15 == 1 { -1.0 } else { 1.0 };
    match top & 0x7fff {
        0x7fff if mantissa == (1u64 << 63) as f64 => sign * f64::INFINITY,
        0x7fff => f64::NAN,
        exponent => sign * mantissa * 2f64.powi(exponent as i32 - 16383 - 63),
    }
}

/// The other way round.
pub fn to_long_float(value: f64) -> [u8; 10] {
    let bits = value.to_bits();
    let (exponent, fraction) = ((bits >> 52 & 0x7ff) as u16, bits & ((1 << 52) - 1));
    let (top, mantissa) = match exponent {
        0 if fraction == 0 => (0, 0),
        // Too small to have its leading 1 as a double, not as one of these.
        0 => (15372 - fraction.leading_zeros() as u16, fraction << fraction.leading_zeros()),
        0x7ff => (0x7fff, 1 << 63 | fraction << 11),
        _ => (exponent + 15360, 1 << 63 | fraction << 11),
    };
    let mut out = [0; 10];
    out[..8].copy_from_slice(&mantissa.to_le_bytes());
    out[8..].copy_from_slice(&(top | ((bits >> 63) as u16 * 0x8000)).to_le_bytes());
    out
}

/// The places in memory that the instruction at `address` uses, other than to put things on the
/// stack, for a moment right before it. Not those relative to fs and gs: a thread's own.
pub fn touched(memory: &dyn Memory, address: u64, is_64: bool, moment: &Moment) -> Vec<(u64, MemoryUse)> {
    let Some(i) = decode(memory, address, is_64) else { return Vec::new() };
    let mut out: Vec<(u64, MemoryUse)> = Vec::new();
    for (used, does) in memory_uses(&i) {
        if let Some(at) = place_of(&used, moment)
            && !out.iter().any(|o| o.0 == at)
        {
            out.push((at, does));
        }
    }
    out
}

/// None for places relative to fs and gs.
pub(crate) fn place_of(used: &UsedMemory, moment: &Moment) -> Option<u64> {
    used.virtual_address(0, |r, _, _| match r {
        Register::ES | Register::CS | Register::SS | Register::DS => Some(0),
        _ if r.is_gpr() => {
            let value = moment.registers[number(r)];
            Some(if r.size() < 8 { value & ((1 << (8 * r.size())) - 1) } else { value })
        }
        _ => None,
    })
}

/// What kind of value an instruction works with in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operand {
    pub size: usize,
    pub is_float: bool,
}

/// None for an instruction that uses no memory, or only the stack or a thread's own.
pub fn operand(memory: &dyn Memory, address: u64, is_64: bool) -> Option<Operand> {
    let i = decode(memory, address, is_64)?;
    // A push or call has no memory operand of its own, a string instruction has one of another kind.
    let names_memory = !i
        .op_kinds()
        .all(|k| matches!(k, OpKind::Register | OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64))
        && i.memory_size() != MemorySize::Unknown;
    if !names_memory || touched(memory, address, is_64, &Moment::new(0)).is_empty() {
        return None;
    }
    let is_float = matches!(i.memory_size(), MemorySize::Float32 | MemorySize::Float64);
    Some(Operand { size: i.memory_size().size(), is_float })
}

impl Operand {
    /// The value at an address right now. None for more than a number.
    pub fn read(self, memory: &dyn Memory, address: u64) -> Option<String> {
        if !matches!(self.size, 1 | 2 | 4 | 8) {
            return None;
        }
        let mut raw = [0; 8];
        memory.read(address, &mut raw[..self.size]).then(|| match (self.is_float, self.size) {
            (true, 4) => float_text(f32::from_le_bytes(raw[..4].try_into().unwrap()) as f64),
            (true, _) => float_text(f64::from_le_bytes(raw)),
            _ => number_text(u64::from_le_bytes(raw), self.size),
        })
    }
}

/// The call that would come back to `address`, if there is one right before it.
pub fn call_before(memory: &dyn Memory, address: u64, is_64: bool) -> Option<u64> {
    let start = address.checked_sub(7)?;
    let bytes = memory.read_vec(start, 7)?;
    // The common ones first: a direct call, then those through a register or memory.
    [5, 2, 3, 6, 7, 4].into_iter().map(|len| address - len).find(|at| {
        let from = (at - start) as usize;
        let i = Decoder::with_ip(if is_64 { 64 } else { 32 }, &bytes[from..], *at, DecoderOptions::NONE).decode();
        i.next_ip() == address
            && !i.is_invalid()
            && matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Code(&'static [u8]);

    impl Memory for Code {
        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            let at = address.wrapping_sub(0x1000) as usize;
            let Some(from) = self.0.get(at..).and_then(|b| b.get(..buffer.len())) else { return false };
            buffer.copy_from_slice(from);
            true
        }
    }

    /// Room behind it, so that it can be read as a whole.
    fn meaning(code: &[u8], set: impl Fn(&mut Moment)) -> Meaning {
        let mut bytes = code.to_vec();
        bytes.resize(32, 0x90);
        let mut moment = Moment::new(1);
        set(&mut moment);
        explain(&Code(bytes.leak()), 0x1000, true, &moment).unwrap()
    }

    #[test]
    fn says_what_an_instruction_did() {
        // sub [rbx+800],edx, as tables expect's tutorial
        let m = meaning(&[0x29, 0x93, 0, 8, 0, 0], |m| m.registers[2] = 2);
        assert_eq!(m.words.as_deref(), Some("Subtracted 2"));
        assert!(m.registers[3] == Use { reads: true, writes: false } && m.registers[2].reads);
        assert_eq!(m.registers.iter().filter(|u| u.reads || u.writes).count(), 2);
        // mov rax,[rax]: the address it used is gone, what it read is there.
        let m = meaning(&[0x48, 0x8b, 0], |m| m.registers[0] = 7);
        assert_eq!(m.words.as_deref(), Some("Read 7"));
        assert!(m.registers[0].writes);
        // movss [rcx],xmm3
        let m = meaning(&[0xf3, 0x0f, 0x11, 0x19], |m| m.vectors[3][..4].copy_from_slice(&12.5f32.to_le_bytes()));
        assert_eq!(m.words.as_deref(), Some("Wrote 12.5"));
        assert!(m.vectors[3].reads);
        // mov [rcx],ah
        let m = meaning(&[0x88, 0x21], |m| m.registers[0] = 0xff00);
        assert_eq!(m.words.as_deref(), Some("Wrote -1"));
        // add dword [rcx],-5
        assert_eq!(meaning(&[0x83, 1, 0xfb], |_| ()).words.as_deref(), Some("Added -5"));
        // xadd [rcx],eax: eax holds something else by now.
        assert_eq!(meaning(&[0x0f, 0xc1, 0x01], |m| m.registers[0] = 9).words, None);
    }

    #[test]
    fn knows_what_an_instruction_is_about_to_touch() {
        let at = |code: &[u8], is_64| {
            let mut bytes = code.to_vec();
            bytes.resize(32, 0x90);
            let mut moment = Moment::new(1);
            moment.registers = std::array::from_fn(|i| 0x1_0000_0000 + 0x100 * i as u64);
            let memory = Code(bytes.leak());
            let out: Vec<u64> = touched(&memory, 0x1000, is_64, &moment).into_iter().map(|t| t.0).collect();
            (out, operand(&memory, 0x1000, is_64).map(|o| (o.size, o.is_float)))
        };
        // sub [rbx+800],edx; the same for 32 bits; movss [rcx+rdx*4],xmm0
        assert_eq!(at(&[0x29, 0x93, 0, 8, 0, 0], true), (vec![0x1_0000_0b00], Some((4, false))));
        assert_eq!(at(&[0x29, 0x93, 0, 8, 0, 0], false), (vec![0xb00], Some((4, false))));
        assert_eq!(at(&[0xf3, 0x0f, 0x11, 0x04, 0x91], true), (vec![0x5_0000_0900], Some((4, true))));
        // mov eax,[rip+10]; movsd copies from rsi to rdi
        assert_eq!(at(&[0x8b, 0x05, 0x10, 0, 0, 0], true).0, [0x1016]);
        assert_eq!(at(&[0xa5], true).0.len(), 2);
        // mov rax,gs:[30]; push rax; mov eax,ebx
        for code in [&[0x65, 0x48, 0x8b, 0x04, 0x25, 0x30, 0, 0, 0][..], &[0x50], &[0x89, 0xd8]] {
            assert_eq!(at(code, true).1, None, "{code:X?}");
        }
    }

    #[test]
    fn a_return_address_has_a_call_before_it() {
        // nop nop, call rel32, nop..., call [rax+10], nop
        let code =
            Code(&[0x90, 0x90, 0xe8, 1, 2, 3, 4, 0x90, 0x90, 0x90, 0x90, 0x90, 0xff, 0x50, 0x10, 0x90, 0x90, 0x90]);
        assert_eq!(call_before(&code, 0x1007, true), Some(0x1002));
        assert_eq!(call_before(&code, 0x100f, true), Some(0x100c));
        assert_eq!(call_before(&code, 0x100b, true), None);
    }

    #[test]
    fn floats_are_short() {
        assert_eq!([0.0, 12.5, 100.0, 0.25, -3.0].map(float_text), ["0", "12.5", "100", "0.25", "-3"]);
    }

    #[test]
    fn values_read_as_the_likeliest_number() {
        let read =
            |value, size| readings(value, size).first().map(|r| format!("({}) {}", r.kind, r.text)).unwrap_or_default();
        assert_eq!([read(0, 8), read(3, 8), read(0x4148_0000, 8)], ["", "(4 bytes) 3", "(float) 12.5"]);
        assert_eq!(
            [read(0x3fc0_0000_4148_0000, 8), read(0x3_0000_0001, 8)],
            ["(2 floats) 12.5, 1.5", "(2 x 4 bytes) 1, 3"]
        );
        assert_eq!(
            [read(0x4028_0000_0000_0000, 8), read(0xffff_ffff_fff8_5ee0, 8)],
            ["(double) 12", "(8 bytes) -500000"]
        );
        assert_eq!([read(0xffff_ffff, 4), read(0x7ff6_1234_5678, 8)], ["(4 bytes) -1", ""]);
    }

    #[test]
    fn reads_the_old_float_registers() {
        // 1, -2.5 and 0 as the processor keeps them, in the layout of fxsave: the second is the top.
        let mut raw = [0; 512];
        (raw[3], raw[4]) = (6 << 3, 0b1100_0000);
        raw[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        raw[32..42].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0x80, 0xff, 0x3f]);
        raw[48..58].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0xa0, 0x00, 0xc0]);
        raw[176] = 7;
        let mut moment = Moment::new(1);
        moment.set_floats(&raw);
        assert_eq!(moment.old_floats.map(|f| f.map(|f| long_float(&f))), {
            let mut out = [None; 8];
            (out[0], out[1]) = (Some(1.0), Some(-2.5));
            out
        });
        assert!(moment.vectors[1][0] == 7 && moment.mxcsr == 0x1f80);
        for value in [0.0, 1.0, -2.5, 0.1, 1e300, f64::INFINITY] {
            assert_eq!(long_float(&to_long_float(value)), value, "{value}");
        }
    }
}
