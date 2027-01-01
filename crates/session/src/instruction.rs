//! An instruction that is typed to take the place of one in the game: its bytes, and what they overwrite.
//! Writing them is `Action::WriteMemory`, so it is undone like any write.

use crate::Session;
use scry_core::asm::{assemble, literal};
use scry_core::code::{Disassembler, Line};

pub struct Replacement {
    /// The bytes of the new instruction.
    pub new: Vec<u8>,
    /// Those that are overwritten, whole: the one that is replaced, and more when the new one is longer.
    pub old: Vec<Line>,
}

impl Replacement {
    /// What is left of the old instructions after the new one.
    pub fn nops(&self) -> usize {
        self.old.iter().map(|l| l.bytes.len()).sum::<usize>() - self.new.len()
    }

    /// How much longer the new one is than the one that was to be replaced.
    pub fn longer_by(&self) -> usize {
        self.new.len().saturating_sub(self.old[0].bytes.len())
    }

    /// What is to be written.
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = self.new.clone();
        bytes.resize(bytes.len() + self.nops(), 0x90);
        bytes
    }
}

impl Session {
    /// What typing `text` over the instruction at `address` would write. Changes nothing.
    pub fn replacement(&mut self, address: u64, text: &str) -> Result<Replacement, String> {
        self.refresh_symbols();
        let process = self.process()?;
        let resolve = |t: &str| literal(t).unwrap_or_else(|| self.eval_ready(t, 0));
        let new = assemble(text, address, process.is_64, 0, &resolve)?;
        if new.is_empty() {
            return Err("this makes no bytes".into());
        }
        // Each is a byte or more, so as many as there are bytes are enough.
        let lines = Disassembler::new(process.is_64, self.modules.clone()).lines(&*process, address, new.len());
        let mut length = 0;
        let old: Vec<Line> = lines
            .into_iter()
            .take_while(|line| {
                let is_needed = length < new.len();
                length += line.bytes.len();
                is_needed
            })
            .collect();
        if old.iter().map(|l| l.bytes.len()).sum::<usize>() < new.len() {
            return Err(format!("there is not enough room to read at {address:X}"));
        }
        Ok(Replacement { new, old })
    }
}
