//! Runs a function of the game in a thread of its own there, with values for it, and gets back what it returned.
//!
//! What calls it is a few instructions of ours in new memory. That memory is only given back once the thread has
//! ended: until then the game may still be in it.

use crate::Memory;
use crate::process::Process;
use std::ffi::c_void;
use std::io::{Error, Result};
use std::mem::{size_of_val, zeroed};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::{CreateRemoteThread, WaitForSingleObject};

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Number(u64),
    Float(f32),
    Double(f64),
    /// The function gets the address of a copy, so what ends it has to be in here.
    Bytes(Vec<u8>),
}

/// A function of the game that runs, or has run.
pub struct Call {
    process: Arc<Process>,
    thread: isize,
    memory: u64,
    /// Where it leaves its result, and after that a 1.
    result: u64,
}

/// Room for the result and the 1.
const RESULT: usize = 16;

impl Call {
    pub fn start(process: &Arc<Process>, address: u64, args: &[Arg]) -> Result<Call> {
        // Anything else would end the game.
        if !can_run(process, address) {
            return Err(Error::other(format!("there is no code at {address:X}")));
        }
        // The length does not depend on where it is, nor on the values.
        let draft = stub(process.is_64, address, &vec![0; args.len()], args, 0);
        let texts: usize =
            args.iter().map(|a| if let Arg::Bytes(b) = a { b.len().next_multiple_of(16) } else { 0 }).sum();
        let result = draft.len().next_multiple_of(16);
        let memory = process.alloc(result + RESULT + texts, None)?;
        let mut call = Call { process: process.clone(), thread: 0, memory, result: memory + result as u64 };
        let mut data = vec![0; RESULT];
        let values: Vec<u64> = args
            .iter()
            .map(|arg| match arg {
                Arg::Number(n) => *n,
                Arg::Float(f) => f.to_bits() as u64,
                Arg::Double(d) => d.to_bits(),
                Arg::Bytes(bytes) => {
                    let at = call.result + data.len() as u64;
                    data.extend(bytes);
                    data.resize(data.len().next_multiple_of(16), 0);
                    at
                }
            })
            .collect();
        let mut all = stub(process.is_64, address, &values, args, call.result);
        all.resize(result, 0xcc);
        all.extend(data);
        process.write(memory, &all)?;
        let thread = unsafe {
            let start =
                std::mem::transmute::<usize, Option<unsafe extern "system" fn(*mut c_void) -> u32>>(memory as usize);
            CreateRemoteThread(process.raw(), std::ptr::null(), 0, start, std::ptr::null(), 0, std::ptr::null_mut())
        };
        if thread.is_null() {
            return Err(Error::last_os_error());
        }
        call.thread = thread as isize;
        Ok(call)
    }

    /// Whether it has ended by then.
    pub fn wait(&self, time: Duration) -> bool {
        self.thread == 0 || unsafe { WaitForSingleObject(self.thread as _, time.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    pub fn is_done(&self) -> bool {
        self.wait(Duration::ZERO)
    }

    /// None when it has not returned: it goes on, it ended its thread by itself, or the game has ended.
    pub fn result(&self) -> Option<u64> {
        let bytes = self.process.read_vec(self.result, 9).filter(|bytes| bytes[8] == 1)?;
        Some(u64::from_le_bytes(bytes[..8].try_into().unwrap()))
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if self.is_done() {
            let _ = self.process.free(self.memory);
        }
        if self.thread != 0 {
            unsafe { CloseHandle(self.thread as _) };
        }
    }
}

fn can_run(process: &Process, address: u64) -> bool {
    const EXECUTE: u32 = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    unsafe {
        let mut info: MEMORY_BASIC_INFORMATION = zeroed();
        VirtualQueryEx(process.raw(), address as *const c_void, &mut info, size_of_val(&info)) != 0
            && info.State == MEM_COMMIT
            && info.Protect & EXECUTE != 0
            && info.Protect & PAGE_GUARD == 0
    }
}

fn stub(is_64: bool, address: u64, values: &[u64], args: &[Arg], result: u64) -> Vec<u8> {
    let mut code = Vec::new();
    if !is_64 {
        // push ebp; mov ebp,esp
        code.extend([0x55, 0x89, 0xe5]);
        let mut push = |value: u32| {
            code.push(0x68);
            code.extend(value.to_le_bytes());
        };
        // The last one first.
        for (value, arg) in values.iter().zip(args).rev() {
            if matches!(arg, Arg::Double(_)) {
                push((value >> 32) as u32);
            }
            push(*value as u32);
        }
        // mov eax,address; call eax; mov [result],eax; mov al,1; mov [result+8],al
        code.push(0xb8);
        code.extend((address as u32).to_le_bytes());
        code.extend([0xff, 0xd0, 0xa3]);
        code.extend((result as u32).to_le_bytes());
        code.extend([0xb0, 1, 0xa2]);
        code.extend((result as u32).wrapping_add(8).to_le_bytes());
        // Right for both kinds of function: those that take their values off the stack, and those that do not.
        // mov esp,ebp; pop ebp; ret 4
        code.extend([0x89, 0xec, 0x5d, 0xc2, 4, 0]);
        return code;
    }
    // push rbp; mov rbp,rsp; sub rsp,room: 16 bytes at a time, as Windows wants it.
    code.extend([0x55, 0x48, 0x89, 0xe5, 0x48, 0x81, 0xec]);
    let room = (values.len().max(4) * 8).next_multiple_of(16) as u32;
    code.extend(room.to_le_bytes());
    for (i, value) in values.iter().enumerate() {
        // In a register for whole numbers, and in the one for floats too: the function knows which it wants.
        let (load, copy): (&[u8], &[u8]) = match i {
            0 => (&[0x48, 0xb9], &[0x66, 0x48, 0x0f, 0x6e, 0xc1]),
            1 => (&[0x48, 0xba], &[0x66, 0x48, 0x0f, 0x6e, 0xca]),
            2 => (&[0x49, 0xb8], &[0x66, 0x49, 0x0f, 0x6e, 0xd0]),
            3 => (&[0x49, 0xb9], &[0x66, 0x49, 0x0f, 0x6e, 0xd9]),
            // mov rax,value; mov [rsp+i*8],rax
            _ => (&[0x48, 0xb8], &[0x48, 0x89, 0x84, 0x24]),
        };
        code.extend(load);
        code.extend(value.to_le_bytes());
        code.extend(copy);
        if i >= 4 {
            code.extend((i as u32 * 8).to_le_bytes());
        }
    }
    // mov rax,address; call rax; mov [result],rax; mov al,1; mov [result+8],al
    code.extend([0x48, 0xb8]);
    code.extend(address.to_le_bytes());
    code.extend([0xff, 0xd0, 0x48, 0xa3]);
    code.extend(result.to_le_bytes());
    code.extend([0xb0, 1, 0xa2]);
    code.extend(result.wrapping_add(8).to_le_bytes());
    // mov rsp,rbp; pop rbp; ret
    code.extend([0x48, 0x89, 0xec, 0x5d, 0xc3]);
    code
}
