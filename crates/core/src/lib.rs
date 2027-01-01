//! Everything that touches the game: processes, memory, scans and code. No UI in here.

pub mod address;
pub mod asm;
pub mod call;
pub mod calls;
pub mod change;
pub mod code;
pub mod code_graph;
pub mod condition;
pub mod dissect;
pub mod exports;
pub mod find_value;
mod hold;
pub mod keys;
pub mod lua_pattern;
pub mod metadata;
pub mod moment;
pub mod origin;
pub mod patches;
pub mod pointer_path;
pub mod pointers;
pub mod process;
pub mod scan;
pub mod script;
pub mod speed;
pub mod starts;
pub mod symbols;
pub mod trace;
pub mod value;
pub mod watch;

/// Something that can be read like a process. Tests use plain buffers.
pub trait Memory: Sync {
    /// Fills the whole buffer, or returns false.
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool;

    fn read_vec(&self, address: u64, len: usize) -> Option<Vec<u8>> {
        let mut buffer = vec![0; len];
        self.read(address, &mut buffer).then_some(buffer)
    }

    /// Reads what it can, page by page if needed. Returns the parts that failed.
    fn read_parts(&self, address: u64, buffer: &mut [u8]) -> Vec<std::ops::Range<usize>> {
        if buffer.is_empty() || self.read(address, buffer) {
            return Vec::new();
        }
        let mut failed: Vec<std::ops::Range<usize>> = Vec::new();
        let mut at = 0;
        while at < buffer.len() {
            let page_end = ((address + at as u64) | 0xfff) + 1 - address;
            let end = (page_end as usize).min(buffer.len());
            if !self.read(address + at as u64, &mut buffer[at..end]) {
                buffer[at..end].fill(0);
                match failed.last_mut() {
                    Some(last) if last.end == at => last.end = end,
                    _ => failed.push(at..end),
                }
            }
            at = end;
        }
        failed
    }
}
