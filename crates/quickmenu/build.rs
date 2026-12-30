// The manifest (DPI per monitor v2, UTF-8) straight through the MSVC linker, without other crates.
fn main() {
    println!("cargo:rerun-if-changed=ponuka.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").map(|e| e != "msvc").unwrap_or(true) {
        return;
    }
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", std::path::Path::new(&root).join("quickmenu.manifest").display());
}
