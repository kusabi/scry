//! What was written to the game by hand, and putting it back.

use crate::Session;
use scry_core::Memory;
use scry_core::process::Process;

/// One `Action::WriteMemory`.
pub struct Write {
    pub id: u64,
    pub address: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    /// It changed code of the game, which goes on doing so until it is put back.
    pub in_code: bool,
}

fn put(process: &Process, address: u64, bytes: &[u8], in_code: bool) -> Result<(), String> {
    let done = if in_code { process.write_code(address, bytes) } else { process.write(address, bytes) };
    done.map_err(|e| format!("cannot write at {address:X}: {e}"))
}

impl Session {
    /// In the order they were made, without those that were put back.
    pub fn writes(&self) -> &[Write] {
        &self.writes
    }

    pub(crate) fn write_memory(&mut self, address: u64, after: Vec<u8>) -> Result<(), String> {
        let process = self.process()?;
        let before = process.read_vec(address, after.len());
        let in_code = process.is_code(address);
        put(&process, address, &after, in_code)?;
        if let Some(before) = before {
            self.write_count += 1;
            self.writes.push(Write { id: self.write_count, address, before, after, in_code });
        }
        Ok(())
    }

    /// What an entry has just written over. In code it is a change like one made by hand: the game goes on running it.
    pub(crate) fn note_write(&mut self, address: u64, before: &[u8], after: &[u8]) {
        let differs = |i: &usize| before[*i] != after[*i];
        let length = before.len().min(after.len());
        let (Some(first), Some(last)) = ((0..length).find(differs), (0..length).rev().find(differs)) else { return };
        self.write_count += 1;
        self.writes.push(Write {
            id: self.write_count,
            address: address + first as u64,
            before: before[first..=last].to_vec(),
            after: after[first..=last].to_vec(),
            in_code: true,
        });
    }

    pub(crate) fn undo_write(&mut self, id: u64) -> Result<(), String> {
        let process = self.process()?;
        let at = self.writes.iter().position(|w| w.id == id).ok_or("this change is gone")?;
        let Write { address, before, after, in_code, .. } = &self.writes[at];
        let (address, size) = (*address, before.len());
        if process.read_vec(address, size).as_ref() != Some(after) {
            let end = address + size as u64;
            let covers = |w: &Write| w.address < end && address < w.address + w.after.len() as u64;
            if self.writes[at + 1..].iter().any(covers) {
                return Err("a later change covers this one: put that one back first".into());
            }
            return Err(format!("{address:X} has changed since, so it was left alone"));
        }
        put(&process, address, before, *in_code)?;
        self.writes.remove(at);
        self.say(format!("Put back {size} bytes at {address:X}"), false);
        Ok(())
    }

    pub(crate) fn restore_code(&mut self) -> Result<(), String> {
        let process = self.process()?;
        while let Some(at) = self.writes.iter().rposition(|w| w.in_code) {
            let Write { address, before, after, .. } = &self.writes[at];
            if process.read_vec(*address, after.len()).as_ref() == Some(after) {
                put(&process, *address, before, true)?;
            }
            self.writes.remove(at);
        }
        Ok(())
    }
}
