fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=engine.rc");
    println!("cargo:rerun-if-changed=../../apps/desktop/src-tauri/icons/icon.ico");
    let version = [
        concat!("MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
        concat!("MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
        concat!("PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
        concat!("VERSION=\"", env!("CARGO_PKG_VERSION"), "\""),
    ];
    embed_resource::compile("engine.rc", version).manifest_required()?;
    Ok(())
}
