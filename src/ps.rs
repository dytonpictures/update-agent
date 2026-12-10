//! Hilfsfunktionen, um PowerShell-Skripte robust auszuführen.

use crate::sys;
use anyhow::{bail, Result};
use base64::Engine;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Duration;

/// Verhindert, dass Hintergrundprozesse ein Konsolenfenster öffnen.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Führt ein PowerShell-Skript aus (Zeitlimit 5 Minuten) und gibt stdout zurück.
pub fn run(script: &str) -> Result<String> {
    run_timeout(script, 5 * sys::MINUTE)
}

/// Führt ein PowerShell-Skript mit eigenem Zeitlimit aus.
/// Das Skript wird als -EncodedCommand übergeben, damit es keine Quoting-Probleme gibt.
pub fn run_timeout(script: &str, timeout: Duration) -> Result<String> {
    let full = format!(
        "$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop'; \
         [Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\n{script}"
    );
    let utf16: Vec<u8> = full.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);

    // Fester Pfad aus System32 – nie "powershell.exe" über die Suchreihenfolge auflösen.
    let mut cmd = Command::new(sys::powershell());
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encoded,
    ])
    .creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, timeout, "PowerShell")?;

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

/// Neustart mit Vorwarnung planen (fester Pfad zu shutdown.exe).
pub fn schedule_reboot(seconds: u32) -> Result<()> {
    let mut cmd = Command::new(sys::system_tool("shutdown.exe"));
    cmd.args([
        "/r",
        "/t",
        &seconds.to_string(),
        "/c",
        "Update-Agent: Neustart zum Abschließen von Updates",
    ])
    .creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, sys::MINUTE, "shutdown")?;
    if !out.status.success() {
        bail!("Neustart konnte nicht geplant werden");
    }
    Ok(())
}
