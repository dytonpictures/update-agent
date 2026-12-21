//! "Mit Windows starten" über den Run-Schlüssel des Benutzers (startet im Tray).

use crate::win::system::ps::CREATE_NO_WINDOW;
use crate::win::system::sys;
use anyhow::{bail, Result};
use std::os::windows::process::CommandExt;
use std::process::Command;

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "UpdateAgent";

fn reg(args: &[&str]) -> Result<bool> {
    let mut cmd = Command::new(sys::system_tool("reg.exe"));
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    Ok(sys::output(&mut cmd, sys::MINUTE, "reg")?.status.success())
}

pub fn is_enabled() -> bool {
    reg(&["query", KEY, "/v", VALUE]).unwrap_or(false)
}

/// Ist der Agent installiert, startet immer die installierte, geschützte Version mit Windows –
/// auch wenn gerade eine heruntergeladene Kopie läuft. Sonst diese EXE.
pub fn set(enabled: bool) -> Result<()> {
    let installed = sys::installed_exe();
    let exe = if installed.exists() {
        installed
    } else {
        std::env::current_exe()?
    };
    set_for(&exe, enabled)
}

/// Wie [`set`], aber für eine bestimmte EXE (z. B. die gerade installierte).
pub fn set_for(exe: &std::path::Path, enabled: bool) -> Result<()> {
    // Nichts eingetragen = nichts zu löschen ("reg delete" würde sonst einen Fehler melden).
    if !enabled && !is_enabled() {
        return Ok(());
    }
    let ok = if enabled {
        let cmd = format!("\"{}\" gui --tray", exe.display());
        reg(&["add", KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &cmd, "/f"])?
    } else {
        reg(&["delete", KEY, "/v", VALUE, "/f"])?
    };
    if !ok {
        bail!("Registry-Eintrag konnte nicht geändert werden");
    }
    Ok(())
}
