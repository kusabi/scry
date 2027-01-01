//! An instruction typed over another one: what is written to the game, and that Undo puts it back.

use scry_core::Memory;
use scry_core::process::Process;
use scry_session::{Action, Session};

/// `sub eax,ecx`, `sub eax,5`, `ret`.
const CODE: [u8; 6] = [0x29, 0xc8, 0x83, 0xe8, 0x05, 0xc3];

#[test]
fn an_instruction_replaces_another_and_is_undone() {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let at = process.alloc(64, None).unwrap();
    process.write(at, &CODE).unwrap();
    let now = || process.read_vec(at, CODE.len()).unwrap();

    // Where, what is typed, how many instructions go, how much longer, what is there afterwards.
    let cases: [(u64, &str, usize, usize, [u8; 6]); 4] = [
        (0, "add eax,ecx", 1, 0, [0x01, 0xc8, 0x83, 0xe8, 0x05, 0xc3]),
        (2, "add al,1", 1, 0, [0x29, 0xc8, 0x04, 0x01, 0x90, 0xc3]),
        (0, "add rax,rcx", 2, 1, [0x48, 0x01, 0xc8, 0x90, 0x90, 0xc3]),
        (0, "nop", 1, 0, [0x90, 0x90, 0x83, 0xe8, 0x05, 0xc3]),
    ];
    for (offset, text, gone, longer, after) in cases {
        let replacement = s.replacement(at + offset, text).unwrap();
        assert_eq!((replacement.old.len(), replacement.longer_by()), (gone, longer), "{text}");
        assert_eq!(now(), CODE, "nothing is written before it is asked for");
        s.apply(Action::WriteMemory { address: at + offset, bytes: replacement.bytes() }).unwrap();
        assert_eq!(now(), after, "{text}");
        s.apply(Action::UndoWrite).unwrap();
        assert_eq!(now(), CODE, "{text}");
    }

    // A jump is made for the place it is written to, and addresses can be typed as everywhere.
    let jump = s.replacement(at, &format!("jmp {:X}", at + 5)).unwrap();
    assert_eq!(jump.bytes(), [0xeb, 0x03]);
    assert!(s.replacement(at, "sbu eax,ecx").is_err());
    assert!(s.replacement(at, "").is_err());
}
