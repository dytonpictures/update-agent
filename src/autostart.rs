//! "Mit Windows starten" über den Run-Schlüssel des Benutzers (startet im Tray).

use crate::ps::CREATE_NO_WINDOW;
use crate::sys;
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

pub fn set(enabled: bool) -> Result<()> {
    let ok = if enabled {
        let exe = std::env::current_exe()?;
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
