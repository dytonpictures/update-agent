//! Bettet das Programmsymbol in die EXE ein (Explorer, Taskleiste, Verknüpfungen, Apps & Features).
//!
//! Das Symbol wird aus derselben Datei gezeichnet wie zur Laufzeit (`src/icon.rs`) und als
//! Windows-Ressource (.res) direkt an den MSVC-Linker gegeben – ohne Ressourcen-Compiler.

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return; // .res versteht nur der MSVC-Linker
    }
    let images: Vec<(u32, Vec<u8>)> = [16, 20, 24, 32, 40, 48, 64, 256]
        .iter()
        .map(|&s| (s, icon::png_rgba(s, s, &icon::rgba(s, false))))
        .collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("app-icon.res");
    std::fs::write(&out, icon::icon_res(&images)).expect("Symbol-Ressource schreiben");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
