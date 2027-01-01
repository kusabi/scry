use scry_core::Memory;
use scry_core::process::Process;
use scry_core::scan::Progress;
use scry_core::script::{
    Block, Env, Found, Mistake, Outcome, Ran, Section, Traces, add_to, read, run, run_script, search,
};

fn go(text: &str, section: Section, before: &Traces, names: &[(&str, u64)], check: bool) -> Result<Outcome, Mistake> {
    let process = Process::open(std::process::id()).unwrap();
    let modules = process.modules().unwrap();
    let lookup = |name: &str| names.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.1);
    let env = Env { process: &process, modules: &modules, lookup: &lookup, no_address: &|_| None };
    let mut found = Found::new();
    loop {
        match run(&env, text, section, before, &found, check)? {
            Ran::Done(outcome) => return Ok(outcome),
            Ran::Search(searches) => found.extend(search(&process, &searches, &Progress::default())?),
        }
    }
}

/// All of this happens in one program: what one test gives back, another would get at once, and to the first it
/// looks as if it was never given back.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Some code of our own to change: returns `rcx + 1`.
fn victim() -> (Process, u64) {
    let process = Process::open(std::process::id()).unwrap();
    // Far from where Windows puts memory by itself, and a hook's memory beside it: once given back, no other thread
    // gets that place before we have seen it free.
    let at = process.alloc(64, Some(0x2000_0000_0000)).unwrap();
    // lea rax,[rcx+1]; nop; nop; ret
    process.write(at, &[0x48, 0x8d, 0x41, 0x01, 0x90, 0x90, 0xc3]).unwrap();
    (process, at)
}

fn call(at: u64, value: u64) -> u64 {
    let code: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(at as usize) };
    code(value)
}

const HOOK: &str = "
{ Game: a test
  Author: us }
[ENABLE]
aobscanregion(hook,victim,victim+40,48 8D 41 ?? 90) // unique
alloc(newmem,$1000,hook)
alloc(factor,8)
label(code)
label(return)
registersymbol(hook factor)
define(SKIP,'x')

newmem:
  mov eax,[factor]
  test eax,eax
  jz code
  imul rcx,rax
code:
  lea rax,[rcx+01]
  jmp return
factor:
  dd #10

hook:
  jmp newmem
  nop 1
return:

[DISABLE]
hook:
  db 48 8D 41 01 90 90
unregistersymbol(hook)
unregistersymbol(factor)
dealloc(newmem)
dealloc(factor)
";

#[test]
fn a_hook_goes_in_and_out() {
    let _alone = alone();
    let (process, at) = victim();
    let names = [("victim", at)];
    let old = process.read_vec(at, 7).unwrap();
    assert_eq!(call(at, 5), 6);

    let checked = go(HOOK, Section::Enable, &Traces::default(), &names, true).unwrap();
    assert!(checked.written > 20);
    assert_eq!(process.read_vec(at, 7).unwrap(), old, "a check changes nothing");

    let on = go(HOOK, Section::Enable, &Traces::default(), &names, false).unwrap();
    assert_eq!(call(at, 5), 51);
    let factor = on.registered.iter().find(|r| r.0 == "factor").unwrap().1;
    process.write(factor, &3u32.to_le_bytes()).unwrap();
    assert_eq!(call(at, 5), 16);
    // The code is not there a second time, which leaves everything as it was.
    let twice = go(HOOK, Section::Enable, &Traces::default(), &names, false).unwrap_err().to_string();
    assert!(twice.contains("line 5") && twice.contains("not found"), "{twice}");
    assert_eq!(call(at, 5), 16);

    let off = go(HOOK, Section::Disable, &on.traces, &names, false).unwrap();
    assert_eq!(off.unregistered, ["hook", "factor"]);
    assert_eq!(process.read_vec(at, 7).unwrap(), old);
    assert_eq!(call(at, 5), 6);
    assert!(process.read_vec(factor, 4).is_none(), "its memory is given back");
}

#[test]
fn data_copies_and_threads() {
    let _alone = alone();
    let (process, at) = victim();
    let names = [("victim", at)];
    let text = "
alloc(mem,256)
assert(victim,48 8D 41 01)
registersymbol(mem)
mem:
  db 'Hi there',0 1 FF
  dw 1234, -1
  dd (float)1.5 (float) -2 mem2-mem
  align 10 CC
mem2:
  readmem(victim,4)
  reassemble(victim)
  dq (double)0.5
thread:
  sub rsp,28
  mov ecx,1
  call kernel32.Sleep
  mov [done],1
@@:
  dec ecx
  jns @b
  jmp @f
  int3
@@:
  add rsp,28
  xor eax,eax
  ret
done:
  dd 0
createthreadandwait(thread)
registersymbol(done)
";
    let on = go(text, Section::Enable, &Traces::default(), &names, false).unwrap();
    let at = |name: &str| on.registered.iter().find(|r| r.0 == name).unwrap().1;
    let bytes = process.read_vec(at("mem"), 56).unwrap();
    assert_eq!(&bytes[..15], b"Hi there\0\x01\xff\x34\x12\xff\xff");
    assert_eq!(bytes[15..19], 1.5f32.to_le_bytes());
    assert_eq!(bytes[19..23], (-2f32).to_le_bytes());
    assert_eq!(bytes[27..32], [0xcc; 5]);
    assert_eq!(bytes[32..40], [0x48, 0x8d, 0x41, 0x01, 0x48, 0x8d, 0x41, 0x01]);
    assert_eq!(bytes[40..48], 0.5f64.to_le_bytes());
    assert_eq!(process.read_vec(at("done"), 1).unwrap(), [1], "the thread ran");
}

#[test]
fn far_labels_make_long_jumps() {
    let _alone = alone();
    let names = [];
    let text = "
alloc(mem,1024)
registersymbol(mem)
mem:
  jmp end
  jz near_one
near_one:
  nop 200
end:
  ret
";
    let on = go(text, Section::Enable, &Traces::default(), &names, false).unwrap();
    let process = Process::open(std::process::id()).unwrap();
    let bytes = process.read_vec(on.registered[0].1, 8).unwrap();
    assert_eq!(bytes[..7], [0xe9, 0x02, 0x02, 0, 0, 0x74, 0], "a long and a short one");
}

#[test]
fn code_is_looked_for_before_anything_happens() {
    let _alone = alone();
    let (process, at) = victim();
    let modules = process.modules().unwrap();
    let lookup = |name: &str| (name == "victim").then_some(at);
    let env = Env { process: &process, modules: &modules, lookup: &lookup, no_address: &|_| None };
    // The second counts from the first, so it has to wait for that.
    let text = "aobscanregion(one,victim,victim+40,48 8D 41 01)\naobscanregion(two,one+1,one+40,90 C3)\ntwo:\n db CC";
    let go = |found: &Found| run(&env, text, Section::Enable, &Traces::default(), found, false);
    let mut found = Found::new();
    for place in [at, at + 5] {
        let Ok(Ran::Search(searches)) = go(&found) else { panic!("nothing left to look for") };
        assert_eq!(searches.len(), 1);
        let progress = Progress::default();
        progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(search(&process, &searches, &progress).is_err(), "cancelled");
        let new = search(&process, &searches, &Progress::default()).unwrap();
        assert_eq!(new.values().collect::<Vec<_>>(), [&place]);
        found.extend(new);
        assert_eq!(process.read_vec(at + 5, 2).unwrap(), [0x90, 0xc3]);
    }
    // What was found has to be there still.
    process.write(at + 5, &[0x91]).unwrap();
    assert!(go(&found).unwrap_err().to_string().contains("line 2: the code for two changed"));
    process.write(at + 5, &[0x90]).unwrap();
    assert!(matches!(go(&found), Ok(Ran::Done(_))));
    assert_eq!(process.read_vec(at + 5, 2).unwrap(), [0xcc, 0xc3]);
}

#[test]
fn lua_is_taken_out_and_its_text_put_in() {
    let text = "// { not closed\n{ a\n b }\nalloc(a,16)\n{$LUA}\nx = { 1 } // 2\n[ENABLE]\ny = '{'\n{$asm}\na:\n nop\n \
                {$lua}\nz = 1\n[DISABLE]\n-- off\n{$asm}\ndealloc(a)\n";
    let blocks = |section| {
        let all = read(text, section).unwrap().blocks();
        all.into_iter().map(|b| (b.line, b.code.trim_start().to_string(), b.code.lines().count())).collect::<Vec<_>>()
    };
    // Every line keeps its number, and a section goes on in the Lua above both, not in that of the other one.
    let head = "x = { 1 } // 2\n\n";
    assert_eq!(blocks(Section::Enable), [(5, format!("{head}y = '{{'"), 8), (12, "z = 1".into(), 13)]);
    assert_eq!(blocks(Section::Disable), [(5, format!("{head}{}-- off", "\n".repeat(7)), 15)]);
    assert!(blocks_of("[ENABLE]\n{$lua}\nx = 1\n[DISABLE]\nnop\n", Section::Disable).is_empty());

    let process = Process::open(std::process::id()).unwrap();
    let env = Env { process: &process, modules: &[], lookup: &|_| None, no_address: &|_| None };
    let check = |texts: &[String]| {
        let script = read(text, Section::Enable).unwrap().fill(texts)?;
        run_script(&env, &script, Section::Enable, &Traces::default(), &Found::new(), true)
    };
    let Ran::Done(done) = check(&["define(N,CC)".into(), "@@:\n db N N // two\n jmp @b".into()]).unwrap() else {
        panic!("there is nothing to look for")
    };
    assert_eq!(done.written, 5);
    let error = check(&[String::new(), "nop\nfoo rax".into()]).unwrap_err();
    assert!(error.line == Some(12) && error.text.contains("\"foo rax\""), "{error}");

    // Lua above the sections: nothing can be added to either.
    assert!(add_to("{$lua}\n[ENABLE]\n{$asm}\nnop\n[DISABLE]\n", "nop", "nop").unwrap_err().contains("Lua"));
    add_to("[ENABLE]\n{$lua}\n// {\n{$asm}\n[DISABLE]\n", "nop", "nop").unwrap();
}

fn blocks_of(text: &str, section: Section) -> Vec<Block> {
    read(text, section).unwrap().blocks()
}

#[test]
fn mistakes_are_named_with_their_line() {
    let _alone = alone();
    for (text, wanted) in [
        ("alloc(a,16)\na:\nmov eax,\nfoo rax", "line 3"),
        ("alloc(a,16)\na:\nfoo rax", "line 3: 'foo'"),
        ("mov eax,1", "before any address"),
        ("alloc(a,16)\nlabel(b)\na:\njmp b", "line 4: the label b"),
        ("alloc(a,16)\na:\njmp nowhere", "'nowhere' is unknown"),
        ("[ENABLE]\n{$lua}\nprint(1)", "needs Lua"),
        ("aobscanmodule(a,nothing.dll,90)", "no module nothing.dll"),
        ("alloc(a,16)\na:\ndb 123", "does not fit"),
    ] {
        let error = go(text, Section::Enable, &Traces::default(), &[], true).unwrap_err().to_string();
        assert!(error.contains(wanted), "{text}\n{error}");
    }
}
