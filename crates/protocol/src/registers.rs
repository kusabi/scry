//! What clients get to see of a stopped thread: its registers and its calls.

use crate::Address;
use serde::{Deserialize, Serialize};

/// One register, in hexadecimal and read as numbers.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct RegisterRow {
    /// `rax`, `st0`, `xmm3`, `mxcsr`: what `SetRegister` takes.
    pub name: String,
    /// All digits of it, 16 for a general register, 20 for `st0`, 32 for `xmm0`.
    pub hex: String,
    /// Read as single-precision numbers, lowest first. Only for vector registers.
    pub singles: Vec<String>,
    /// Read as double-precision numbers. For `st0` to `st7` it is the one value.
    pub doubles: Vec<String>,
    /// What the value looks like. Only for general registers.
    pub hint: Option<ValueHint>,
}

/// What a value looks like, going by the memory of the target.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct ValueHint {
    pub kind: HintKind,
    /// `called by game.exe+1A2B`, `game.exe+1A2B`, `→ (float) 1.5`, `stack +28`, `(4 bytes) 10`.
    pub text: String,
    /// The place in a module that it names, to show.
    pub address: Option<Address>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HintKind {
    /// It follows a call: a return address, or one left over from an earlier call.
    Call,
    /// In a module.
    Module,
    /// Memory that can be read.
    Pointer,
    /// A place on the stack of the thread.
    Stack,
    /// No address: read as a number.
    Number,
}

/// Eight bytes of the stack.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct StackWord {
    /// From the stack pointer, in bytes.
    pub offset: u64,
    /// 16 hexadecimal digits.
    pub value: String,
    pub hint: Option<ValueHint>,
}

/// A bit of the flags register.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct FlagRow {
    /// `zf`: what `SetRegister` takes, with 0 or 1.
    pub name: String,
    pub set: bool,
    /// Whether it may be changed.
    pub editable: bool,
}

/// The registers of the thread that is shown while the program is stopped.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct RegistersView {
    pub thread: u32,
    /// `rax` to `r15`, then `rip`.
    pub general: Vec<RegisterRow>,
    /// The whole register, and its bits.
    pub flags: RegisterRow,
    pub bits: Vec<FlagRow>,
    /// `st0` to `st7`.
    pub x87: Vec<RegisterRow>,
    /// `xmm0` to `xmm15`.
    pub vector: Vec<RegisterRow>,
    /// The control, status and tag words of the x87, and `mxcsr`.
    pub control: Vec<RegisterRow>,
}

/// A call that led to where the program stands.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FrameRow {
    /// Where it stands: for the first row the next instruction, for the others where the call
    /// returns to.
    pub address: Address,
    /// `module+offset`, if the address is in a module.
    pub location: Option<String>,
    /// `module.Function+offset`, if it has a name.
    pub name: Option<String>,
    /// The stack pointer in that frame. For a guess, where the return address was found.
    pub sp: Address,
    /// Whether it was worked out from the unwind tables. If not, it is a guess: an address on
    /// the stack that follows a call, which may be left over from earlier calls.
    pub exact: bool,
}
