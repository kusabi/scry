fn main() {
    // Tauri watches its config but not the icon, which is built into the program.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    tauri_build::build()
}
