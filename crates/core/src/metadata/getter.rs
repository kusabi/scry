//! Follows a small function of the game without running it, such as one that only reads a field. What it does says
//! where that field is, in whatever version of the program this is.

use crate::Memory;
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

/// Neither is ever read from the game: what is there is made up.
const STACK: u64 = 0x7fff_0000;
const RETURN: u64 = 0x7ffe_0000;
/// Longer ones are not what we look for.
const MOST_STEPS: usize = 64;
const CODE: usize = 128;

pub struct Getter {
    start: u64,
    code: Vec<u8>,
    is_64: bool,
}

struct State<'a> {
    registers: [u64; 16],
    /// What was put on the stack.
    stack: Vec<(u64, u64)>,
    is_zero: bool,
    is_64: bool,
    read: &'a mut dyn FnMut(u64, usize) -> Option<u64>,
}

fn cut(value: u64, size: usize) -> u64 {
    if size >= 8 { value } else { value & ((1 << (size * 8)) - 1) }
}

fn extend(value: u64, from: usize) -> u64 {
    let shift = 64 - from.min(8) * 8;
    ((value << shift) as i64 >> shift) as u64
}

impl State<'_> {
    fn register(&self, r: Register) -> Option<u64> {
        // The second byte of one is not worth it.
        let is_high = matches!(r, Register::AH | Register::BH | Register::CH | Register::DH);
        (r.is_gpr() && !is_high).then(|| cut(self.registers[r.full_register().number()], r.size()))
    }

    fn set_register(&mut self, r: Register, value: u64) -> Option<()> {
        self.register(r)?;
        let old = &mut self.registers[r.full_register().number()];
        *old = match r.size() {
            // Writing half a register clears the rest of it, writing less does not.
            4 | 8 => cut(value, r.size()),
            size => *old & !cut(u64::MAX, size) | cut(value, size),
        };
        Some(())
    }

    fn place(&self, code: &Instruction) -> Option<u64> {
        if code.has_segment_prefix() {
            return None;
        }
        let part = |r: Register| if r == Register::None { Some(0) } else { self.register(r) };
        let base = if code.is_ip_rel_memory_operand() { 0 } else { part(code.memory_base())? };
        let index = part(code.memory_index())?.wrapping_mul(code.memory_index_scale() as u64);
        let at = base.wrapping_add(index).wrapping_add(code.memory_displacement64());
        Some(if self.is_64 { at } else { at & 0xffff_ffff })
    }

    fn load(&mut self, at: u64, size: usize) -> Option<u64> {
        if let Some((_, value)) = self.stack.iter().rfind(|(place, _)| *place == at) {
            return Some(cut(*value, size));
        }
        (self.read)(at, size).map(|value| cut(value, size))
    }

    fn size(&self, code: &Instruction, i: u32) -> usize {
        match code.op_kind(i) {
            OpKind::Register => code.op_register(i).size(),
            _ => code.memory_size().size(),
        }
    }

    fn value(&mut self, code: &Instruction, i: u32) -> Option<u64> {
        match code.op_kind(i) {
            OpKind::Register => self.register(code.op_register(i)),
            OpKind::Memory => {
                let at = self.place(code)?;
                self.load(at, code.memory_size().size())
            }
            kind if (OpKind::Immediate8..=OpKind::Immediate32to64).contains(&kind) => Some(code.immediate(i)),
            _ => None,
        }
    }

    /// Only into registers and the stack: a function that changes the game is not one of these.
    fn store(&mut self, code: &Instruction, value: u64) -> Option<()> {
        if code.op_kind(0) == OpKind::Register {
            return self.set_register(code.op_register(0), value);
        }
        let at = self.place(code)?;
        (at.abs_diff(STACK) < 0x1000).then(|| self.stack.push((at, value)))
    }

    fn move_stack(&mut self, by: i64) -> u64 {
        let top = &mut self.registers[Register::RSP.number()];
        *top = top.wrapping_add_signed(by);
        *top
    }

    fn pop(&mut self) -> Option<u64> {
        let word = if self.is_64 { 8 } else { 4 };
        let at = self.registers[Register::RSP.number()];
        let value = self.load(at, word)?;
        self.move_stack(word as i64);
        Some(value)
    }
}

impl Getter {
    pub fn new(memory: &dyn Memory, start: u64, is_64: bool) -> Option<Self> {
        let mut code = vec![0; CODE];
        // It may be the last function before a page that cannot be read.
        let failed = memory.read_parts(start, &mut code);
        code.truncate(failed.first().map_or(CODE, |f| f.start));
        (!code.is_empty()).then_some(Getter { start, code, is_64 })
    }

    /// What it returns for this argument. None when it does more than reading and comparing.
    pub fn run(&self, argument: u64, read: &mut dyn FnMut(u64, usize) -> Option<u64>) -> Option<u64> {
        let mut state =
            State { registers: [0; 16], stack: vec![(STACK, RETURN)], is_zero: false, is_64: self.is_64, read };
        state.registers[Register::RSP.number()] = STACK;
        if self.is_64 {
            state.registers[Register::RCX.number()] = argument;
        } else {
            state.stack.push((STACK + 4, argument));
        }
        let bits = if self.is_64 { 64 } else { 32 };
        let word = bits as i64 / 8;
        let mut decoder = Decoder::with_ip(bits, &self.code, self.start, DecoderOptions::NONE);
        for _ in 0..MOST_STEPS {
            let code = decoder.decode();
            let mut go = None;
            match code.mnemonic() {
                Mnemonic::Mov | Mnemonic::Movzx => {
                    let value = state.value(&code, 1)?;
                    state.store(&code, value)?;
                }
                Mnemonic::Movsx | Mnemonic::Movsxd => {
                    let value = extend(state.value(&code, 1)?, state.size(&code, 1));
                    state.store(&code, value)?;
                }
                Mnemonic::Lea => {
                    let at = state.place(&code)?;
                    state.store(&code, at)?;
                }
                Mnemonic::Add
                | Mnemonic::Sub
                | Mnemonic::And
                | Mnemonic::Or
                | Mnemonic::Xor
                | Mnemonic::Test
                | Mnemonic::Cmp => {
                    let is_same = code.op1_kind() == OpKind::Register && code.op0_register() == code.op1_register();
                    let (a, b) = match code.mnemonic() {
                        // Whatever was in it.
                        Mnemonic::Xor if is_same => (0, 0),
                        _ => (state.value(&code, 0)?, state.value(&code, 1)?),
                    };
                    let value = match code.mnemonic() {
                        Mnemonic::Add => a.wrapping_add(b),
                        Mnemonic::Sub | Mnemonic::Cmp => a.wrapping_sub(b),
                        Mnemonic::Or => a | b,
                        Mnemonic::Xor => a ^ b,
                        _ => a & b,
                    };
                    let value = cut(value, state.size(&code, 0));
                    state.is_zero = value == 0;
                    if !matches!(code.mnemonic(), Mnemonic::Test | Mnemonic::Cmp) {
                        state.store(&code, value)?;
                    }
                }
                Mnemonic::Push => {
                    let value = state.value(&code, 0)?;
                    let at = state.move_stack(-word);
                    state.stack.push((at, value));
                }
                Mnemonic::Pop => {
                    let value = state.pop()?;
                    state.store(&code, value)?;
                }
                Mnemonic::Leave => {
                    state.registers[Register::RSP.number()] = state.registers[Register::RBP.number()];
                    state.registers[Register::RBP.number()] = state.pop()?;
                }
                Mnemonic::Je if state.is_zero => go = Some(code.near_branch_target()),
                Mnemonic::Jne if !state.is_zero => go = Some(code.near_branch_target()),
                Mnemonic::Je | Mnemonic::Jne | Mnemonic::Nop | Mnemonic::Endbr64 => {}
                Mnemonic::Jmp if code.op0_kind() != OpKind::Memory && code.op0_kind() != OpKind::Register => {
                    go = Some(code.near_branch_target());
                }
                Mnemonic::Ret => {
                    let is_ours = state.pop()? == RETURN;
                    return is_ours.then_some(cut(state.registers[0], word as usize));
                }
                _ => return None,
            }
            if let Some(to) = go {
                // Another function does the work: nothing here is so long.
                let at = to.checked_sub(self.start).filter(|at| (*at as usize) < self.code.len())?;
                decoder.set_position(at as usize).ok()?;
                decoder.set_ip(to);
            }
        }
        None
    }

    /// How far from its argument the one value is that it reads and returns.
    pub fn offset(&self) -> Option<u64> {
        const ARGUMENT: u64 = 0x1000_0000;
        const MARK: u64 = 0x5a5a_5a5a;
        let mut last = None;
        let found = self.run(ARGUMENT, &mut |at, _| {
            last = Some(at);
            Some(MARK)
        })?;
        let offset = last?.checked_sub(ARGUMENT)?;
        (found == MARK && offset < 0x1000).then_some(offset)
    }

    /// How far from its argument the place is that it returns.
    pub fn distance(&self) -> Option<u64> {
        const ARGUMENT: u64 = 0x1000_0000;
        let found = self.run(ARGUMENT, &mut |_, _| None)?;
        found.checked_sub(ARGUMENT).filter(|offset| *offset < 0x1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Code(&'static [u8]);

    impl Memory for Code {
        fn read(&self, address: u64, out: &mut [u8]) -> bool {
            let at = (address - 0x1000) as usize;
            self.0.get(at..at + out.len()).map(|b| out.copy_from_slice(b)).is_some()
        }
    }

    fn getter(code: &'static [u8], is_64: bool) -> Getter {
        Getter { start: 0x1000, code: code.into(), is_64 }
    }

    #[test]
    fn says_where_a_field_is() {
        // mov eax, [rcx+58]; ret
        assert_eq!(getter(&[0x8b, 0x41, 0x58, 0xc3], true).offset(), Some(0x58));
        // push ebp; mov ebp, esp; mov eax, [ebp+8]; mov eax, [eax+38]; pop ebp; ret
        let code = &[0x55, 0x8b, 0xec, 0x8b, 0x45, 0x08, 0x8b, 0x40, 0x38, 0x5d, 0xc3];
        assert_eq!(getter(code, false).offset(), Some(0x38));
        // lea rax, [rcx+100]; ret
        let code = &[0x48, 0x8d, 0x81, 0, 1, 0, 0, 0xc3];
        assert_eq!(getter(code, true).distance(), Some(0x100));
        assert_eq!(getter(code, true).offset(), None, "it reads nothing");
    }

    #[test]
    fn follows_the_way_for_its_argument() {
        // test byte [rcx+30], 4; jne +3; xor eax, eax; ret; mov rax, [rcx]; movsxd rax, dword [rax+5c];
        // mov rax, [rcx+rax*8+40]; ret
        let code = &[
            0xf6, 0x41, 0x30, 4, 0x75, 3, 0x33, 0xc0, 0xc3, 0x48, 0x8b, 0x01, 0x48, 0x63, 0x40, 0x5c, 0x48, 0x8b, 0x44,
            0xc1, 0x40, 0xc3,
        ];
        let mut flags = 4;
        let run = |flags| {
            getter(code, true).run(0x5000, &mut |at, _| match at {
                0x5030 => Some(flags),
                0x5000 => Some(0x6000),
                0x605c => Some(3),
                0x5058 => Some(0x7777),
                _ => None,
            })
        };
        assert_eq!(run(flags), Some(0x7777));
        flags = 0;
        assert_eq!(run(flags), Some(0), "it has none");
    }

    #[test]
    fn gives_up_on_anything_else() {
        assert_eq!(getter(&[0xe8, 0, 0, 0, 0, 0xc3], true).run(1, &mut |_, _| Some(0)), None, "a call");
        assert_eq!(getter(&[0xeb, 0xfe], true).run(1, &mut |_, _| Some(0)), None, "it never ends");
        assert_eq!(getter(&[0x89, 0x01, 0xc3], true).run(1, &mut |_, _| Some(0)), None, "it writes to the game");
        assert_eq!(getter(&[0x8b], true).run(1, &mut |_, _| Some(0)), None, "cut off");
        assert!(Getter::new(&Code(&[0xc3]), 0x1000, true).is_none());
    }
}
