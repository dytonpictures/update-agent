//! Hilfsfunktionen, um PowerShell-Skripte robust auszuführen.

use anyhow::{bail, Context, Result};
use base64::Engine;
use std::os::windows::process::CommandExt;
use std::process::Command;

/// Verhindert, dass Hintergrundprozesse ein Konsolenfenster öffnen.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Führt ein PowerShell-Skript aus und gibt stdout (getrimmt) zurück.
/// Das Skript wird als -EncodedCommand übergeben, damit es keine Quoting-Probleme gibt.
pub fn run(script: &str) -> Result<String> {
    let full = format!(
        "$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop'; \
         [Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\n{script}"
    );
    let utf16: Vec<u8> = full.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);

    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("powershell.exe konnte nicht gestartet werden")?;

    if !out.status.success() {
        bail!(
            "PowerShell-Fehler: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Läuft der Prozess mit Administratorrechten?
pub fn is_admin() -> bool {
    run("([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent())\
         .IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)")
        .map(|s| s.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Wartet Windows auf einen Neustart?
pub fn reboot_pending() -> bool {
    run("(Test-Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired') -or \
         (Test-Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending')")
        .map(|s| s.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}
