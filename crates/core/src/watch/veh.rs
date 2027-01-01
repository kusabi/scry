//! Catches the processor's reports inside the game, with a vectored exception handler of ours, as the original's VEH
//! debugger does. No debugger is attached, so also threads that hide from debuggers report, and the game is not
//! told that it has one.
//!
//! The handler notes all about a hit in a ring in the game, which we empty. A watch goes on at once. At a breakpoint,
//! after a step and at an `int3` the thread waits for our answer, as it would for a debugger's: we may have changed its
//! registers, and it may be for the game to deal with after all.
//!
//! The handler stays in the game once it is there, idle: a report may still be on its way, and the game ends on one
//! that nobody takes. A later [`Watcher`] finds it again. When we are not heard of any more, waiting threads go on.

use super::*;
use crate::exports::find;
use crate::speed::place;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, SetEvent, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SET_CONTEXT,
    THREAD_SUSPEND_RESUME, WaitForSingleObject,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};

const MAGIC: &[u8; 16] = b"scry veh 7\0\0\0\0\0\0";
/// Where things are in the block.
const MASK: u64 = 0x10;
const CODE_MASK: u64 = 0x14;
const ALIVE: u64 = 0x18;
const HEAD: u64 = 0x1c;
/// How long a thread sleeps between looks, as Windows takes it: 1 ms from now.
const NAP: u64 = 0x20;
/// Which of the places stop the game: their threads wait.
const STOP_MASK: u64 = 0x28;
const CODE: u64 = 0x40;
const STUB: u64 = 0x980;
/// Copies of Windows' few instructions that lead into its kernel: to sleep, to wait and to wake us. In Windows' own a breakpoint may be, or a
/// step may look for its end, and a thread of the handler must not run into either.
const SLEEP: u64 = 0x880;
const WAIT: u64 = 0x8c0;
const SET: u64 = 0x900;
const COPY_SIZE: usize = 0x40;
/// The event that wakes us, and how long a thread waits for its answer before it looks whether we are still there.
const ARRIVED: u64 = 0x30;
const PATIENCE: u64 = 0x38;
/// Where each of the places is to be, and what stays of debug register 7 without ours.
const PLACES: u64 = 0xf00;
const WITHOUT: u64 = 0xf20;
const RING: u64 = 0x1000;
/// Hits that can wait for us. A thread with one more waits.
const ENTRIES: u32 = 256;
const ENTRY: u64 = 0x1500;
/// In an entry. Its first number says whose turn it is.
const THREAD: u64 = 4;
const STACK_LENGTH: u64 = 8;
const WAITS: u64 = 0xc;
const CONTEXT_AT: u64 = 0x10;
/// 0 until we answer: 1 for dealt with, 2 for the game to see to.
const REPLY: u64 = 0x4e0;
const EXCEPTION: u64 = 0x4e4;
const ADDRESS: u64 = 0x4e8;
const STACK_AT: u64 = 0x500;
/// One event for each entry, which its thread waits on. They are handles of the game.
const EVENTS: u64 = RING + ENTRIES as u64 * ENTRY;
const SIZE: u64 = EVENTS + ENTRIES as u64 * 8;
/// Windows counts 100 ns here, at the same place in every program.
const CLOCK: u64 = 0x7FFE_0008;

/// The handler. It only calls Windows to sleep, and changes only what Windows lets a function change.
///
/// A thread waits while the ring is full, so that no hit is lost, and for our answer where it has to. Not once we have
/// not been heard of for two seconds: then it goes on without the watches, and an `int3` is left to the game.
///
/// A place that was moved or taken out can be back in a thread: while a program handles an exception, Windows keeps the
/// old ones for it. Whoever runs into one loses ours, and we set them again. It would report the same instruction for
/// ever otherwise, as nothing says any more that the place is one of code.
const HANDLER_64: &str = "
handler:
  push rbx
  push rsi
  push rdi
  mov r8,[rcx]
  mov r9,[rcx+8]
  xor r10d,r10d
  mov esi,1
  mov eax,[r8]
  cmp eax,80000003
  je breakpoint
  cmp eax,80000004
  jne pass
  mov rax,[r8+10]
  mov rdx,CODE_START
  sub rax,rdx
  cmp rax,940
  jb done
  mov rax,[r9+68]
  mov r10d,eax
  and r10d,[MASK]
  and r10d,0F
  je unsure
  test eax,4000
  jne ring
  mov esi,r10d
  and esi,[STOP_MASK]
  jmp ring
breakpoint:
unsure:
  mov rax,CLOCK
  mov eax,[rax]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge pass
ring:
  mov eax,1
  lock xadd [HEAD],eax
  mov r11d,eax
  and eax,0FF
  imul eax,eax,1500
  mov rbx,RING
  add rbx,rax
wait:
  cmp [rbx],r11d
  je free
  pause
  mov rax,CLOCK
  mov eax,[rax]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge give_up
  push r8
  push r9
  push r10
  push r11
  sub rsp,20
  xor ecx,ecx
  mov rdx,NAP
  mov rax,DELAY
  call rax
  add rsp,20
  pop r11
  pop r10
  pop r9
  pop r8
  jmp wait
free:
  mov rax,gs:[30]
  mov eax,[rax+48]
  mov [rbx+4],eax
  mov [rbx+0C],esi
  mov dword ptr [rbx+4E0],0
  mov eax,[r8]
  mov [rbx+4E4],eax
  mov rax,[r8+10]
  mov [rbx+4E8],rax
  mov rsi,r9
  lea rdi,[rbx+10]
  mov ecx,4D0
  rep movsb
  mov rsi,[r9+98]
  xor ecx,ecx
  mov rax,gs:[30]
  cmp rsi,[rax+10]
  jb stacked
  mov rcx,[rax+8]
  sub rcx,rsi
  jbe no_stack
  cmp rcx,1000
  jbe stacked
  mov ecx,1000
  jmp stacked
no_stack:
  xor ecx,ecx
stacked:
  mov [rbx+8],ecx
  lea rdi,[rbx+500]
  rep movsb
  inc r11d
  mov [rbx],r11d
  cmp dword ptr [rbx+0C],0
  jne waiting
  xor ecx,ecx
  mov rdx,PLACES
next_place:
  bt r10d,ecx
  jnc right_place
  mov rax,[r9+rcx*8+48]
  cmp rax,[rdx+rcx*8]
  jne old_place
right_place:
  inc ecx
  cmp ecx,4
  jb next_place
  and dword ptr [r9+30],FFFFFFEF
resume:
  mov eax,[CODE_MASK]
  and eax,r10d
  je done
  or dword ptr [r9+44],10000
  jmp done
old_place:
  mov eax,[WITHOUT]
  and [r9+70],rax
  or dword ptr [r9+30],10
  jmp done
waiting:
  push r8
  push r9
  push r10
  push r11
  sub rsp,20
  mov rax,ARRIVED
  mov rcx,[rax]
  xor edx,edx
  mov rax,SET
  call rax
  add rsp,20
  pop r11
  pop r10
  pop r9
  pop r8
answer:
  cmp dword ptr [rbx+4E0],0
  jne replied
  mov rax,CLOCK
  mov eax,[rax]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge abandoned
  push r8
  push r9
  push r10
  push r11
  sub rsp,20
  mov eax,r11d
  dec eax
  and eax,0FF
  mov rdx,EVENTS
  mov rcx,[rdx+rax*8]
  xor edx,edx
  mov r8,PATIENCE
  mov rax,WAIT
  call rax
  add rsp,20
  pop r11
  pop r10
  pop r9
  pop r8
  jmp answer
replied:
  lea rsi,[rbx+10]
  mov rdi,r9
  mov ecx,4D0
  rep movsb
  and dword ptr [r9+30],FFFFFFEF
  mov esi,[rbx+4E0]
  add r11d,0FF
  mov [rbx],r11d
  cmp esi,1
  je done
  jmp pass
abandoned:
  cmp dword ptr [rbx+4E4],80000003
  je pass
give_up:
  cmp dword ptr [r8],80000003
  je pass
  test r10d,r10d
  je pass
  mov qword ptr [r9+70],0
  or dword ptr [r9+30],10
  jmp resume
done:
  mov eax,FFFFFFFF
  jmp out
pass:
  xor eax,eax
out:
  pop rdi
  pop rsi
  pop rbx
  ret
";

const HANDLER_32: &str = "
handler:
  push ebp
  push ebx
  push esi
  push edi
  mov eax,[esp+14]
  mov edx,[eax]
  mov ebp,[eax+4]
  xor ecx,ecx
  mov esi,1
  mov eax,[edx]
  cmp eax,80000003
  je breakpoint
  cmp eax,80000004
  jne pass
  mov eax,[edx+0C]
  sub eax,CODE_START
  cmp eax,940
  jb done
  mov eax,[ebp+14]
  mov ecx,eax
  and ecx,[MASK]
  and ecx,0F
  je unsure
  test eax,4000
  jne ring
  mov esi,ecx
  and esi,[STOP_MASK]
  jmp ring
breakpoint:
unsure:
  mov eax,[CLOCK]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge pass
ring:
  mov edi,edx
  push ecx
  mov eax,1
  lock xadd [HEAD],eax
  push eax
  and eax,0FF
  imul eax,eax,1500
  mov ebx,RING
  add ebx,eax
wait:
  mov eax,[esp]
  cmp [ebx],eax
  je free
  pause
  mov eax,[CLOCK]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge give_up
  push NAP
  push 0
  mov eax,DELAY
  call eax
  jmp wait
free:
  mov eax,fs:[24]
  mov [ebx+4],eax
  mov [ebx+0C],esi
  mov dword ptr [ebx+4E0],0
  mov eax,[edi]
  mov [ebx+4E4],eax
  mov eax,[edi+0C]
  mov [ebx+4E8],eax
  mov dword ptr [ebx+4EC],0
  mov esi,ebp
  lea edi,[ebx+10]
  mov ecx,2CC
  rep movsb
  mov esi,[ebp+C4]
  xor ecx,ecx
  mov eax,fs:[4]
  cmp esi,fs:[8]
  jb stacked
  sub eax,esi
  jbe stacked
  mov ecx,eax
  cmp ecx,1000
  jbe stacked
  mov ecx,1000
stacked:
  mov [ebx+8],ecx
  lea edi,[ebx+500]
  rep movsb
  mov eax,[esp]
  inc eax
  mov [ebx],eax
  cmp dword ptr [ebx+0C],0
  jne waiting
  mov edx,[esp+4]
  xor ecx,ecx
next_place:
  bt edx,ecx
  jnc right_place
  mov eax,[ebp+ecx*4+4]
  cmp eax,[ecx*8+PLACES]
  jne old_place
right_place:
  inc ecx
  cmp ecx,4
  jb next_place
  and dword ptr [ebp],FFFFFFEF
resume:
  pop eax
  pop eax
  and eax,[CODE_MASK]
  je done
  or dword ptr [ebp+C0],10000
  jmp done
old_place:
  pop eax
  pop eax
  mov eax,[WITHOUT]
  and [ebp+18],eax
  or dword ptr [ebp],10
  jmp done
waiting:
  push 0
  push [ARRIVED]
  mov eax,SET
  call eax
answer:
  cmp dword ptr [ebx+4E0],0
  jne replied
  mov eax,[CLOCK]
  sub eax,[ALIVE]
  cmp eax,1312D00
  jge abandoned
  mov eax,[esp]
  and eax,0FF
  push PATIENCE
  push 0
  push [EVENTS+eax*8]
  mov eax,WAIT
  call eax
  jmp answer
replied:
  lea esi,[ebx+10]
  mov edi,ebp
  mov ecx,2CC
  rep movsb
  and dword ptr [ebp],FFFFFFEF
  mov esi,[ebx+4E0]
  pop eax
  add eax,100
  mov [ebx],eax
  pop eax
  cmp esi,1
  je done
  jmp pass
abandoned:
  cmp dword ptr [ebx+4E4],80000003
  je drop_pass
  jmp disarm
give_up:
  cmp dword ptr [edi],80000003
  je drop_pass
disarm:
  cmp dword ptr [esp+4],0
  je drop_pass
  mov dword ptr [ebp+18],0
  or dword ptr [ebp],10
  jmp resume
drop_pass:
  pop eax
  pop eax
  jmp pass
done:
  mov eax,FFFFFFFF
  jmp out
pass:
  xor eax,eax
out:
  pop edi
  pop esi
  pop ebx
  pop ebp
  ret 4
";

/// Run once, in a thread of its own.
const ADD_64: &str = "
  sub rsp,28
  mov ecx,1
  mov rdx,CODE_START
  mov rax,ADD
  call rax
  add rsp,28
  xor eax,eax
  ret
";

const ADD_32: &str = "
  push CODE_START
  push 1
  mov eax,ADD
  call eax
  xor eax,eax
  ret 4
";

/// The handler in one game.
pub(super) struct Veh {
    process: Arc<Process>,
    at: u64,
    /// The number of the oldest hit that has not been taken.
    next: u32,
    /// The number of the first hit that is for us. Those before it were for whoever was here last.
    first: u32,
    /// Places of the processor that we have ever used in this game: a report about one may still come.
    ours: u8,
    /// Our own handles of the game's events.
    arrived: isize,
    wakes: Vec<isize>,
    /// Those after it that have.
    taken: HashSet<u32>,
}

/// One report, as the handler noted it.
pub(super) struct Report {
    pub number: u32,
    pub thread: u32,
    /// The thread waits for [`Veh::answer`].
    pub waits: bool,
    pub exception: i32,
    pub address: u64,
    pub context: Vec<u8>,
    pub stack: Vec<u8>,
}

fn now() -> u32 {
    unsafe { (CLOCK as *const u32).read_volatile() }
}

impl Veh {
    /// Puts the handler into the game, or finds the one from before.
    pub(super) fn install(process: &Arc<Process>) -> Result<Veh, String> {
        let cannot = |e: std::io::Error| format!("cannot put the handler into the game: {e}");
        let is_ours = |at: u64| process.read_vec(at, MAGIC.len()).is_some_and(|b| b == MAGIC);
        let before = process.regions().into_iter().find(|r| r.size >= SIZE && is_ours(r.base));
        let mut veh = Veh {
            process: process.clone(),
            at: before.as_ref().map_or(0, |r| r.base),
            next: 0,
            first: 0,
            ours: 0,
            taken: HashSet::new(),
            arrived: 0,
            wakes: Vec::new(),
        };
        if before.is_none() {
            let mut modules = process.modules().map_err(cannot)?;
            // A 32-bit program has Windows' 64-bit modules above its own.
            modules.retain(|m| process.is_64 || m.base < 1 << 32);
            let function =
                |name: &str| find(&**process, &modules, name).ok_or_else(|| format!("this game has no {name}"));
            let add = function("ntdll.RtlAddVectoredExceptionHandler")?;
            let delay = function("ntdll.NtDelayExecution")?;
            let wait = function("ntdll.NtWaitForSingleObject")?;
            let set = function("ntdll.NtSetEvent")?;
            veh.at = process.alloc(SIZE as usize, None).map_err(cannot)?;
            let at = veh.at;
            let names = [
                ("CODE_START", at + CODE),
                ("MASK", at + MASK),
                ("STOP_MASK", at + STOP_MASK),
                ("CODE_MASK", at + CODE_MASK),
                ("ALIVE", at + ALIVE),
                ("HEAD", at + HEAD),
                ("RING", at + RING),
                ("PLACES", at + PLACES),
                ("WITHOUT", at + WITHOUT),
                ("CLOCK", CLOCK),
                ("ADD", add),
                ("DELAY", at + SLEEP),
                ("WAIT", at + WAIT),
                ("SET", at + SET),
                ("ARRIVED", at + ARRIVED),
                ("PATIENCE", at + PATIENCE),
                ("EVENTS", at + EVENTS),
                ("NAP", at + NAP),
            ];
            let is_64 = process.is_64;
            let (handler, stub) = if is_64 { (HANDLER_64, ADD_64) } else { (HANDLER_32, ADD_32) };
            for (from, to) in [(delay, SLEEP), (wait, WAIT), (set, SET)] {
                let windows = process.read_vec(from, COPY_SIZE).ok_or("cannot read Windows' code in the game")?;
                process.write(at + to, &windows).map_err(cannot)?;
            }
            process.write(at + PATIENCE, &(-1_000_000i64).to_le_bytes()).map_err(cannot)?;
            let handler = place(handler, at + CODE, is_64, &names)?;
            let stub = place(stub, at + STUB, is_64, &names)?;
            if handler.len() as u64 > SLEEP - CODE {
                return Err("the handler does not fit in its place".into());
            }
            process.write(at + NAP, &(-10_000i64).to_le_bytes()).map_err(cannot)?;
            process.write(at + CODE, &handler).map_err(cannot)?;
            process.write(at + STUB, &stub).map_err(cannot)?;
        }
        let word = |at: u64| {
            let b = process.read_vec(at, 4).ok_or("cannot read the handler in the game")?;
            Ok::<u32, String>(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        veh.ours = word(veh.at + MASK)? as u8;
        if before.is_none() {
            for i in 0..ENTRIES {
                veh.put(veh.entry(i) - veh.at, i);
            }
            veh.set_masks([0; SLOTS], 0, 0, 0);
        } else {
            veh.set_masks([0; SLOTS], 0, 0, 0);
            veh.first = word(veh.at + HEAD)?;
            veh.next = veh.first.wrapping_sub(ENTRIES);
            // Some of them may not be written yet, so they are taken as they come. Who had one left out would wait
            // for ever for its place in the ring.
            for number in (0..ENTRIES).map(|i| veh.next.wrapping_add(i)) {
                if word(veh.entry(number))? == number.wrapping_add(ENTRIES) {
                    veh.taken.insert(number);
                }
            }
            veh.skip_taken();
        }
        veh.open_events(before.is_none()).map_err(cannot)?;
        veh.live();
        if before.is_none() {
            process.run_thread(veh.at + STUB, Some(Duration::from_secs(5))).map_err(cannot)?;
            // Last, so that a half made one is never taken for ours.
            process.write(veh.at, MAGIC).map_err(cannot)?;
        }
        Ok(veh)
    }

    fn open_events(&mut self, is_new: bool) -> std::io::Result<()> {
        // More than attaching asks for.
        let theirs = unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, self.process.pid) };
        if theirs.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let result = self.share_events(is_new, theirs);
        unsafe { CloseHandle(theirs) };
        result
    }

    fn share_events(&mut self, is_new: bool, theirs: HANDLE) -> std::io::Result<()> {
        let ours = unsafe { GetCurrentProcess() };
        let copy = |from: HANDLE, handle: HANDLE, to: HANDLE| unsafe {
            let mut out = std::ptr::null_mut();
            match DuplicateHandle(from, handle, to, &mut out, 0, 0, DUPLICATE_SAME_ACCESS) {
                0 => Err(std::io::Error::last_os_error()),
                _ => Ok(out),
            }
        };
        for at in std::iter::once(ARRIVED).chain((0..ENTRIES as u64).map(|i| EVENTS + i * 8)) {
            let handle = if is_new {
                let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
                if event.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let in_game = copy(ours, event, theirs)?;
                self.process.write(self.at + at, &(in_game as u64).to_le_bytes())?;
                event
            } else {
                let in_game = self.process.read_vec(self.at + at, 8);
                let in_game = in_game.ok_or_else(|| std::io::Error::other("cannot read the handler"))?;
                let in_game = u64::from_le_bytes(std::array::from_fn(|i| in_game[i]));
                copy(theirs, in_game as usize as HANDLE, ours)?
            };
            match at {
                ARRIVED => self.arrived = handle as isize,
                _ => self.wakes.push(handle as isize),
            }
        }
        Ok(())
    }

    /// Until a thread waits for us, or for about so long.
    pub(super) fn wait(&self, milliseconds: u32) {
        unsafe { WaitForSingleObject(self.arrived as HANDLE, milliseconds) };
    }

    fn put(&self, offset: u64, value: u32) {
        let _ = self.process.write(self.at + offset, &value.to_le_bytes());
    }

    fn entry(&self, number: u32) -> u64 {
        self.at + RING + (number % ENTRIES) as u64 * ENTRY
    }

    /// Before the places are set in any thread: which of them are ours, which of those are instructions, and which
    /// stop the game.
    pub(super) fn set_masks(&mut self, places: [u64; SLOTS], ours: u8, code: u8, stops: u8) {
        self.ours |= ours;
        for (i, place) in places.iter().enumerate() {
            let _ = self.process.write(self.at + PLACES + i as u64 * 8, &place.to_le_bytes());
        }
        let enabled = (0..SLOTS).filter(|i| self.ours & 1 << i != 0).fold(0, |all, i| all | 0b11 << (2 * i));
        self.put(WITHOUT, !enabled);
        self.put(CODE_MASK, code as u32);
        self.put(STOP_MASK, stops as u32);
        self.put(MASK, self.ours as u32);
    }

    /// Places that we or whoever was here last have used: a thread may still have something in them.
    pub(super) fn ours(&self) -> u8 {
        self.ours
    }

    /// Whether a thread there is busy with the handler.
    pub(super) fn has(&self, address: u64) -> bool {
        address.wrapping_sub(self.at) < RING
    }

    /// We are still here.
    pub(super) fn live(&self) {
        self.put(ALIVE, now());
    }

    /// The next report, if one is there. They need not be ready in order: a thread may be held halfway.
    pub(super) fn take(&mut self) -> Option<Report> {
        let word = |bytes: &[u8], o: u64| {
            let o = o as usize;
            u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        let mut head = None;
        let mut number = self.next;
        let header = loop {
            if !self.taken.contains(&number) {
                let header = self.process.read_vec(self.entry(number), CONTEXT_AT as usize)?;
                if word(&header, 0) == number.wrapping_add(1) {
                    break header;
                }
            }
            let head = *match &mut head {
                Some(head) => head,
                none => none.insert(word(&self.process.read_vec(self.at + HEAD, 4)?, 0)),
            };
            number = number.wrapping_add(1);
            let ahead = head.wrapping_sub(number) as i32;
            if ahead <= 0 || number.wrapping_sub(self.next) >= ENTRIES {
                return None;
            }
        };
        let at = self.entry(number);
        if (number.wrapping_sub(self.first) as i32) < 0 {
            // Its thread does the same again, and then it is for us or for nobody.
            match word(&header, WAITS) {
                0 => self.put(at - self.at, number.wrapping_add(ENTRIES)),
                _ if word(&self.process.read_vec(at + REPLY, 4)?, 0) == 0 => self.put(at + REPLY - self.at, 1),
                _ => {}
            }
            self.taken.insert(number);
            self.skip_taken();
            return self.take();
        }
        let size = if self.process.is_64 { 0x4d0 } else { 0x2cc };
        let context = self.process.read_vec(at + CONTEXT_AT, size)?;
        let stack = self.process.read_vec(at + STACK_AT, word(&header, STACK_LENGTH).min(STACK as u32) as usize)?;
        let about = self.process.read_vec(at + EXCEPTION, 12)?;
        let report = Report {
            number,
            thread: word(&header, THREAD),
            waits: word(&header, WAITS) != 0,
            exception: word(&about, 0) as i32,
            address: word(&about, ADDRESS - EXCEPTION) as u64 | (word(&about, ADDRESS - EXCEPTION + 4) as u64) << 32,
            context,
            stack,
        };
        // A waiting thread gives its entry back itself.
        if !report.waits {
            self.put(at - self.at, number.wrapping_add(ENTRIES));
        }
        self.taken.insert(number);
        self.skip_taken();
        Some(report)
    }

    fn skip_taken(&mut self) {
        while self.taken.remove(&self.next) {
            self.next = self.next.wrapping_add(1);
        }
    }

    /// Lets a waiting thread go on, with these registers. `handled`: the game is not to see it.
    pub(super) fn answer(&self, number: u32, context: &[u8], handled: bool) {
        let at = self.entry(number);
        let _ = self.process.write(at + CONTEXT_AT, context);
        self.put(at + REPLY - self.at, if handled { 1 } else { 2 });
        unsafe { SetEvent(self.wakes[(number % ENTRIES) as usize] as HANDLE) };
    }
}

impl Drop for Veh {
    fn drop(&mut self) {
        for handle in std::iter::once(self.arrived).chain(self.wakes.drain(..)) {
            if handle != 0 {
                unsafe { CloseHandle(handle as HANDLE) };
            }
        }
    }
}

/// What it takes to set the places in a thread.
pub(super) const RIGHTS: u32 =
    THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION;
