//! Class names of .NET, on a program of our own (`dotnet/Game.cs`) built with the compiler that comes with Windows, and
//! run by the Framework as 64 and 32 bit and by each .NET that is installed: `just test-live`.

#![allow(clippy::unwrap_used, reason = "a panic is how a test fails")]
#![allow(clippy::undocumented_unsafe_blocks, reason = "plain calls on handles of the test's own")]

use scry_core::Memory;
use scry_core::process::Process;
use scry_engine::Engine as Session;
use scry_protocol::{Address, ClassDo, ClassName, ClassView, ClassesView, Client, Reply, Request, pipe_name};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SUSPEND_RESUME, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

type Engine = Arc<Session>;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
}

struct Game {
    child: Child,
    says: BufReader<std::process::ChildStdout>,
    /// `static Hero.Gold` and `offset Health`, as it says itself.
    truth: HashMap<String, u64>,
}

impl Game {
    fn start(mut command: Command) -> Game {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let says = BufReader::new(child.stdout.take().unwrap());
        let mut game = Game { child, says, truth: HashMap::new() };
        loop {
            let line = game.line();
            if line == "ready" {
                return game;
            }
            let (what, number) = line.rsplit_once(' ').unwrap_or_else(|| panic!("{line}"));
            game.truth.insert(what.into(), number.parse().unwrap());
        }
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        assert!(self.says.read_line(&mut line).unwrap() > 0, "the program ended");
        line.trim().into()
    }

    fn go_on(&mut self) {
        writeln!(self.child.stdin.as_mut().unwrap()).unwrap();
        assert_eq!(self.line(), "done");
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
    }
}

/// Builds the program and the library that it loads late, as 64 or 32 bit.
fn build(bits: u32) -> PathBuf {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let compiler = Path::new(&windows).join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dotnet-{}-{bits}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let platform = if bits == 32 { "/platform:x86" } else { "/platform:x64" };
    // Enough of them that the runtime needs new memory for them, which is then high up.
    let padding: String = (0..20_000).map(|i| format!("public static long P{i};")).collect();
    let away = format!(
        "namespace Far {{ public static class Away {{ public static int Value = 4321; {padding} \
         public static int Bump() {{ return ++Value; }} }} }}"
    );
    std::fs::write(folder.join("Far.cs"), away).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("dotnet").join("Game.cs");
    let program = folder.join("Shop.exe");
    let compile = |args: &[&str]| {
        let built = Command::new(&compiler).current_dir(&folder).args(["/nologo", platform]).args(args).output();
        let built = built.unwrap();
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stdout));
    };
    compile(&["/target:library", "/out:Far.dll", "Far.cs"]);
    compile(&["/unsafe", "/optimize+", "/r:Far.dll", "/out:Shop.exe", source.to_str().unwrap()]);
    if bits == 32 {
        // Says that it copes with addresses above 2 GB, which the compiler has no switch for.
        let mut bytes = std::fs::read(&program).unwrap();
        let header = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
        bytes[header + 22] |= 0x20;
        std::fs::write(&program, bytes).unwrap();
    }
    program
}

/// The versions of .NET that are installed for 64-bit programs.
fn runtimes() -> Vec<String> {
    let Ok(listed) = Command::new("dotnet").arg("--list-runtimes").output() else { return Vec::new() };
    let listed = String::from_utf8_lossy(&listed.stdout);
    let versions = listed.lines().filter_map(|l| l.strip_prefix("Microsoft.NETCore.App ")?.split(' ').next());
    versions.map(str::to_string).collect()
}

/// The inspectors that a process has running.
fn inspectors_of(parent: u32) -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            if entry.th32ParentProcessID == parent && name.starts_with("scry-inspector") {
                out.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        CloseHandle(snapshot).unwrap();
    }
    out
}

fn inspectors() -> Vec<u32> {
    inspectors_of(std::process::id())
}

fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn resolve(engine: &Engine, name: &str) -> Result<u64, String> {
    match engine.handle(Request::Resolve { address: name.into() })? {
        Reply::Resolve(address) => Ok(address.0),
        other => panic!("{other:?}"),
    }
}

fn classes(engine: &Engine, text: &str) -> ClassesView {
    match engine.handle(Request::Classes { text: text.into(), members: false }) {
        Ok(Reply::Classes(view)) => view,
        other => panic!("{other:?}"),
    }
}

fn details(engine: &Engine, class: &ClassName) -> ClassView {
    match engine.handle(Request::ClassDetails { class: class.clone() }) {
        Ok(Reply::ClassDetails(view)) => view,
        other => panic!("{other:?}"),
    }
}

fn check(command: Command, bits: u32, what: &str) {
    let mut game = Game::start(command);
    let process = Process::open(game.child.id()).unwrap();
    let engine = Session::start_in(None);
    engine.handle(Request::Attach { pid: game.child.id() }).unwrap();
    let view = wait_for(&format!("{what}: no classes"), || {
        let view = classes(&engine, "Hero");
        assert_eq!(view.problem, None, "{what}");
        Some(view).filter(|view| view.count > 0)
    });
    assert!(view.title == ".NET" && !view.compiles, "{what}: {view:?}");
    assert_eq!(inspectors().len(), 1, "{what}");

    // Where the program itself says they are.
    for (name, at) in game.truth.iter().filter_map(|(key, at)| Some((key.strip_prefix("static ")?, *at))) {
        assert_eq!(resolve(&engine, name), Ok(at), "{what}: {name}");
    }
    let gold = resolve(&engine, "Shop.Hero.Gold").unwrap();
    assert_eq!(process.read_vec(gold, 4).unwrap(), 1234u32.to_le_bytes(), "{what}");
    if bits == 32 {
        let far = resolve(&engine, "Far.Away.Value").unwrap();
        assert!(far >= 0x8000_0000, "{what}: {far:X} is not high up");
        assert_eq!(process.read_vec(far, 4).unwrap(), 4322u32.to_le_bytes(), "{what}");
    }
    let unused = resolve(&engine, "Later.Value").unwrap_err();
    assert!(unused.contains("until the game uses its class"), "{what}: {unused}");

    let hero = view.rows[0].class.clone();
    assert_eq!(hero.name, "Shop.Hero", "{what}");
    let shown = details(&engine, &hero);
    assert_eq!(shown.parents[0].text, "Unit", "{what}");
    let field = |name: &str| shown.fields.iter().find(|f| f.name == name).unwrap();
    for name in ["Health", "Speed", "Nick"] {
        let offset = field(name).offset.as_ref().unwrap_or_else(|| panic!("{what}: {name}"));
        assert_eq!(u64::from_str_radix(offset, 16).unwrap(), game.truth[&format!("offset {name}")], "{what}: {name}");
    }
    assert_eq!(field("Gold").value.as_deref(), Some("1234"), "{what}");
    assert_eq!(field("Temper").value.as_deref(), Some("7"), "{what}");
    assert_eq!(field("Most").value.as_deref(), Some("99"), "{what}");
    assert_eq!(field("Current").address, Some(Address(game.truth["static Hero.Current"])), "{what}");

    // What is inside a struct inside an object lands where the program has it.
    engine.handle(Request::Class(ClassDo::AddType { class: hero.clone() })).unwrap();
    match engine.handle(Request::Known) {
        Ok(Reply::Known(known)) => assert!(known.types.iter().any(|t| t.name == shown.type_name), "{what}"),
        other => panic!("{other:?}"),
    }
    // The way from a name to an entry of the table.
    engine.handle(Request::Class(ClassDo::AddEntry { class: hero.clone(), field: "Score".into() })).unwrap();

    // Methods: one that has run, one that has not, and after it has.
    let spend = wait_for(&format!("{what}: no code"), || resolve(&engine, "Hero:Spend").ok());
    let method = |name: &str| details(&engine, &hero).methods.into_iter().find(|m| m.name == name).unwrap();
    assert_eq!(method("Spend").address, Some(Address(spend)), "{what}");
    let never = resolve(&engine, "Hero:Never").unwrap_err();
    assert!(never.contains("the game has not run it"), "{what}: {never}");
    assert!(method("Never").address.is_none() && method("Never").no_code.is_some(), "{what}");
    match engine.handle(Request::ClassUsers { class: hero.clone(), member: "Gold".into() }) {
        Ok(Reply::ClassUsers(users)) => assert!(users.iter().any(|u| u.text == "Hero.Spend"), "{what}: {users:?}"),
        other => panic!("{other:?}"),
    }
    game.go_on();
    wait_for(&format!("{what}: new code is not seen"), || resolve(&engine, "Hero:Never").ok());

    // It hangs: the question ends, and everything else goes on.
    let hung = inspectors()[0];
    unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME, false, hung).unwrap();
        assert_eq!(NtSuspendProcess(handle), 0);
        CloseHandle(handle).unwrap();
    }
    let started = Instant::now();
    let lost = wait_for(&format!("{what}: a hang is not noticed"), || resolve(&engine, "Hero.Gold").err());
    assert!(lost.contains("did not answer"), "{what}: {lost}");
    assert!(started.elapsed() < Duration::from_secs(10), "{what}: {:?}", started.elapsed());
    let told = || classes(&engine, "Hero").problem.filter(|p| p.contains("did not answer"));
    wait_for(&format!("{what}: the page does not say why"), told);
    assert!(!inspectors().contains(&hung), "{what}");
    // By itself another one is started.
    wait_for(&format!("{what}: not back after a hang"), || resolve(&engine, "Hero.Gold").ok());

    // It crashes.
    let crashed = inspectors()[0];
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, crashed).unwrap();
        TerminateProcess(handle, 1).unwrap();
        CloseHandle(handle).unwrap();
    }
    let lost = wait_for(&format!("{what}: a crash is not noticed"), || resolve(&engine, "Hero.Gold").err());
    assert!(lost.contains("stopped unexpectedly"), "{what}: {lost}");
    engine.handle(Request::Class(ClassDo::Read)).unwrap();
    wait_for(&format!("{what}: not back after a crash"), || resolve(&engine, "Hero.Gold").ok());

    assert!(game.child.try_wait().unwrap().is_none(), "{what}: the program ended");
    engine.handle(Request::Detach { keep_patches: false }).unwrap();
    wait_for(&format!("{what}: still runs after detaching"), || inspectors().is_empty().then_some(()));
}

/// An engine that dies takes its inspector with it, even one that hangs and so cannot see that nobody asks any more.
fn ends_with_the_engine(program: &Path) {
    let game = Game::start(Command::new(program));
    let mut client = Client::connect_with(&pipe_name(), Path::new(env!("CARGO_BIN_EXE_scry-engine"))).unwrap();
    client.request(Request::Attach { pid: game.child.id() }).unwrap().unwrap();
    let engine = client.hello.pid;
    let inspector = wait_for("the engine starts no inspector", || {
        // A status is what lets the session go on.
        client.request(Request::Resolve { address: "Hero.Gold".into() }).unwrap().ok()?;
        inspectors_of(engine).first().copied()
    });
    let handle = unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME | PROCESS_SYNCHRONIZE, false, inspector).unwrap();
        assert_eq!(NtSuspendProcess(handle), 0);
        handle
    };
    unsafe {
        let engine = OpenProcess(PROCESS_TERMINATE, false, engine).unwrap();
        TerminateProcess(engine, 1).unwrap();
        CloseHandle(engine).unwrap();
        assert_eq!(WaitForSingleObject(handle, 10_000), WAIT_OBJECT_0, "the inspector outlives the engine");
        CloseHandle(handle).unwrap();
    }
}

/// One test, as the inspectors that run are counted.
#[test]
#[ignore = "builds and runs .NET programs"]
fn reads_running_dotnet_programs() {
    // For the engine of its own at the end. SAFETY: before anything else starts or reads the environment.
    unsafe { std::env::set_var("SCRY_PIPE", format!("scry-dotnet-{}", std::process::id())) };
    let (game, small) = (build(64), build(32));
    check(Command::new(&game), 64, "Framework 64");
    check(Command::new(&small), 32, "Framework 32");
    for version in runtimes() {
        // The same program, run by .NET instead.
        let config = game.with_extension("runtimeconfig.json");
        let framework = format!(r#"{{"name":"Microsoft.NETCore.App","version":"{version}"}}"#);
        std::fs::write(&config, format!(r#"{{"runtimeOptions":{{"framework":{framework}}}}}"#)).unwrap();
        let mut command = Command::new("dotnet");
        command.arg("exec").arg("--runtimeconfig").arg(&config).arg(&game);
        check(command, 64, &format!(".NET {version}"));
    }
    ends_with_the_engine(&game);
    for program in [game, small] {
        _ = std::fs::remove_dir_all(program.parent().unwrap());
    }
}
