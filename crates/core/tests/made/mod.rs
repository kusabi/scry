//! Programs for the tests to attach to, made with `rustc` alone, as that can also make them for 32 bit.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Makes the program from this file, which is named from the folder of the crate. Not if that was done before.
pub fn program(from: &str, is_64: bool) -> PathBuf {
    let bits = if is_64 { "x86_64" } else { "i686" };
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(from);
    let name = from.file_stem().unwrap().to_string_lossy().into_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let program = folder.join(format!("{}-{name}-{bits}.exe", env!("CARGO_CRATE_NAME")));
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let changed = |path: &Path| path.metadata().and_then(|about| about.modified()).ok();
    if changed(&program) < changed(&from) {
        // Under another name first: half of it must never be taken for the program.
        let new = folder.join(format!("{name}-{bits}-{}.exe", std::process::id()));
        let target = format!("{bits}-pc-windows-msvc");
        let mut rustc = Command::new("rustc");
        let done = rustc.args(["--edition", "2024", "--target", &target]).arg(from).arg("-o").arg(&new).status();
        assert!(done.unwrap().success(), "is {target} installed? rustup target add {target}");
        std::fs::rename(new, &program).unwrap();
    }
    program
}
