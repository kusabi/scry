//! The code that goes into the game: for each function a new one, which asks the old one and works out our time.
//!
//! No register changes but those with the answer. The addresses of what it reads are written into it, so it goes on
//! without us.

use super::{ASKED, Block, Clock, NEWEST, Shape, WINDOWS};
use crate::asm::assemble;
use std::collections::HashMap;

/// Works out our time. The clock was read before this, and what is newest is read here: a change is written well
/// before the time that it counts from, so whoever has read such a time also finds the change.
const OUR_TIME_64: &str = "
our_time:
  mov edx,[ASKED]
  test edx,edx
  jne look
  mov dword ptr [ASKED],1
look:
  mov edx,[NEWEST]
  mov r8d,40
earlier:
  mov r9d,edx
  and r9d,3F
  lea r9,[r9+r9*2]
  lea r9,[rcx+r9*8]
  mov r10,rax
  sub r10,[r9]
  jae found
  dec edx
  dec r8d
  jne earlier
  xor r10d,r10d
found:
  mov rax,r10
  mul qword ptr [r9+10]
  shrd rax,rdx,20
  add rax,[r9+8]
  ret
";

/// The same with the time in edx:eax.
const OUR_TIME_32: &str = "
our_time:
  push ebx
  push esi
  push edi
  push ebp
  mov esi,eax
  mov edi,edx
  mov ebx,[ASKED]
  test ebx,ebx
  jne look
  mov dword ptr [ASKED],1
look:
  mov ebx,[NEWEST]
  mov ebp,40
earlier:
  mov eax,ebx
  and eax,3F
  lea eax,[eax+eax*2]
  lea edx,[ecx+eax*8]
  cmp esi,[edx]
  mov eax,edi
  sbb eax,[edx+4]
  jae found
  dec ebx
  dec ebp
  jne earlier
  mov ecx,edx
  xor esi,esi
  xor edi,edi
  jmp times
found:
  sub esi,[edx]
  sbb edi,[edx+4]
  mov ecx,edx
times:
  mov eax,esi
  mul dword ptr [ecx+10]
  mov ebx,edx
  xor ebp,ebp
  mov eax,esi
  mul dword ptr [ecx+14]
  add ebx,eax
  adc ebp,edx
  mov eax,edi
  mul dword ptr [ecx+10]
  add ebx,eax
  adc ebp,edx
  mov eax,edi
  imul eax,[ecx+14]
  add ebp,eax
  mov eax,ebx
  mov edx,ebp
  add eax,[ecx+8]
  adc edx,[ecx+0C]
  pop ebp
  pop edi
  pop esi
  pop ebx
  ret
";

const SAVE_64: &str = "push rcx\npush rdx\npush r8\npush r9\npush r10\npush r11\nsub rsp,38\n";
const RESTORE_64: &str = "add rsp,38\npop r11\npop r10\npop r9\npop r8\npop rdx\npop rcx\nret\n";

/// Windows itself gets the real time: the exact time of day, for one, is counted on from the real counter. Nothing
/// has been pushed yet, and `eax` is for the answer anyway.
const FOR_WINDOWS_64: &str = "mov rax,[rsp]\nsub rax,[FROM]\ncmp rax,LENGTH\njb windows\n";
const FOR_WINDOWS_32: &str = "mov eax,[esp]\nsub eax,FROM\ncmp eax,LENGTH\njb windows\n";

/// `ORIGINAL` holds the address of the old function, `CHANGES` is the list of the clock.
fn text_64(shape: Shape) -> String {
    let work = match shape {
        Shape::Counter => {
            "lea rcx,[rsp+20]\ncall qword ptr [ORIGINAL]\nmov [rsp+28],rax\nmov rax,[rsp+20]\nmov rcx,CHANGES\n\
             call our_time\nmov rcx,[rsp+60]\nmov [rcx],rax\nmov rax,[rsp+28]\n"
        }
        Shape::Ticks64 => "call qword ptr [ORIGINAL]\nmov rcx,CHANGES\ncall our_time\n",
        Shape::Ticks32 => "call qword ptr [ORIGINAL]\nmov rcx,CHANGES\ncall our_time\nmov eax,eax\n",
        Shape::Media => {
            "call qword ptr [ORIGINAL]\nmov rcx,ANCHOR\nsub eax,ecx\nadd rax,rcx\nmov rcx,CHANGES\ncall our_time\n\
             mov eax,eax\n"
        }
    };
    [SAVE_64, work, RESTORE_64].concat()
}

fn text_32(shape: Shape) -> String {
    match shape {
        Shape::Counter => {
            "push ecx\npush edx\nsub esp,8\npush esp\ncall dword ptr [ORIGINAL]\npush eax\nmov eax,[esp+4]\n\
             mov edx,[esp+8]\nmov ecx,CHANGES\ncall our_time\nmov ecx,[esp+18]\nmov [ecx],eax\nmov [ecx+4],edx\n\
             pop eax\nadd esp,8\npop edx\npop ecx\nret 4\n"
        }
        Shape::Ticks64 => "push ecx\ncall dword ptr [ORIGINAL]\nmov ecx,CHANGES\ncall our_time\npop ecx\nret\n",
        Shape::Ticks32 => {
            "push ecx\npush edx\ncall dword ptr [ORIGINAL]\nmov ecx,CHANGES\ncall our_time\npop edx\npop ecx\nret\n"
        }
        Shape::Media => {
            "push ecx\npush edx\ncall dword ptr [ORIGINAL]\nxor edx,edx\nsub eax,ANCHOR_LOW\nadd eax,ANCHOR_LOW\n\
             adc edx,ANCHOR_HIGH\nmov ecx,CHANGES\ncall our_time\npop edx\npop ecx\nret\n"
        }
    }
    .into()
}

/// What works out our time.
pub(super) fn our_time(block: &Block, at: u64) -> Result<Vec<u8>, String> {
    let text = if block.is_64 { OUR_TIME_64 } else { OUR_TIME_32 };
    let names = [("ASKED", block.at + ASKED), ("NEWEST", block.at + NEWEST)];
    place(text, at, block.is_64, &names)
}

/// The new function. `original` is where the address of the old one is.
pub(super) fn entry(block: &Block, shape: Shape, original: u64, our_time: u64, at: u64) -> Result<Vec<u8>, String> {
    let (work, check, back) = match block.is_64 {
        true => (text_64(shape), FOR_WINDOWS_64, "windows:\njmp qword ptr [ORIGINAL]\n"),
        false => (text_32(shape), FOR_WINDOWS_32, "windows:\njmp dword ptr [ORIGINAL]\n"),
    };
    let own = block.windows.iter().enumerate().map(|(i, (from, length))| {
        // 64-bit code cannot take off such a big number at once, so it is in memory too.
        let from = if block.is_64 { block.at + WINDOWS + i as u64 * 8 } else { *from };
        check.replace("FROM", &format!("{from:X}")).replace("LENGTH", &format!("{length:X}"))
    });
    let text = own.chain([work, back.into()]).collect::<String>();
    let names = [
        ("ORIGINAL", original),
        ("CHANGES", block.changes(Clock::of(shape))),
        ("ANCHOR", block.anchor),
        ("ANCHOR_LOW", block.anchor & 0xffff_ffff),
        ("ANCHOR_HIGH", block.anchor >> 32),
        ("our_time", our_time),
    ];
    place(&text, at, block.is_64, &names)
}

/// Assembles lines with labels, over and over until every jump has the length that it needs.
pub(crate) fn place(text: &str, at: u64, is_64: bool, names: &[(&str, u64)]) -> Result<Vec<u8>, String> {
    let mut places: HashMap<&str, u64> = names.iter().copied().collect();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    for label in lines.iter().filter_map(|l| l.strip_suffix(':')) {
        places.insert(label, at);
    }
    let mut lengths = vec![0; lines.len()];
    for _ in 0..20 {
        let (mut code, mut is_settled) = (Vec::new(), true);
        for (i, line) in lines.iter().enumerate() {
            let here = at + code.len() as u64;
            if let Some(label) = line.strip_suffix(':') {
                is_settled &= places.insert(label, here) == Some(here);
                continue;
            }
            let resolve = |name: &str| match places.get(name) {
                Some(place) => Ok(*place),
                None => u64::from_str_radix(name, 16).map_err(|_| format!("'{name}' is unknown")),
            };
            let bytes = assemble(line, here, is_64, lengths[i], &resolve)?;
            lengths[i] = bytes.len();
            code.extend(bytes);
        }
        if is_settled {
            return Ok(code);
        }
    }
    Err("the code does not come to rest".into())
}
