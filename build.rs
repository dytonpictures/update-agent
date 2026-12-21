//! Bettet Programmsymbol, Versionsangaben (Name „Update-Agent“, Herausgeber, Version) und das Manifest in die
//! EXE ein (Explorer, Taskleiste, Task-Manager, Verknüpfungen, Apps & Features; Manifest: Windows-Version, lange Pfade).
//!
//! Das Symbol wird aus derselben Datei gezeichnet wie zur Laufzeit (`src/kern/icon.rs`) und als
//! Windows-Ressource (.res) direkt an den MSVC-Linker gegeben – ohne Ressourcen-Compiler.

#[path = "src/kern/icon.rs"]
#[allow(dead_code)]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/kern/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return; // .res versteht nur der MSVC-Linker
    }
    let images: Vec<(u32, Vec<u8>)> = [16, 20, 24, 32, 40, 48, 64, 256]
        .iter()
        .map(|&s| (s, icon::png_rgba(s, s, &icon::rgba(s, false))))
        .collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("app-icon.res");
    let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let description = if std::env::var_os("CARGO_FEATURE_DEBUG_TOOLS").is_some() {
        "Update-Agent (Debug-Build)"
    } else {
        "Update-Agent"
    };
    let mut res = icon::icon_res(&images);
    res.extend_from_slice(&icon::version_res(&version, description));
    res.extend_from_slice(&icon::manifest_res());
    std::fs::write(&out, res).expect("Ressourcen schreiben");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
