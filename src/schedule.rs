//! Geplanter Task über die Windows-Aufgabenplanung (schtasks).

use crate::ps::CREATE_NO_WINDOW;
use crate::sys;
use anyhow::{bail, Result};
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const TASK_NAME: &str = "UpdateAgent";

fn schtasks(args: &[&str]) -> Result<String> {
    let mut cmd = Command::new(sys::system_tool("schtasks.exe"));
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, sys::MINUTE, "schtasks")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!(
            "schtasks ist fehlgeschlagen (als Administrator ausführen?): {}",
            err.trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Legt einen täglichen (oder wöchentlichen, wenn `day` gesetzt ist) Task an.
///
/// Sicherheit: Der Task läuft mit höchsten Rechten. Läge die EXE in einem Ordner,
/// den der normale Benutzer beschreiben darf, könnte jedes Programm sie austauschen
/// und bekäme beim nächsten Lauf Adminrechte. Deshalb nur von einem geschützten Ort.
pub fn create(time: &str, day: Option<&str>) -> Result<()> {
    create_for(&std::env::current_exe()?, time, day)
}

/// Wie [`create`], aber für eine bestimmte EXE (z. B. die gerade installierte).
pub fn create_for(exe: &std::path::Path, time: &str, day: Option<&str>) -> Result<()> {
    if !sys::exe_is_protected(exe) {
        bail!(
            "Aus Sicherheitsgründen nur aus einem geschützten Ordner möglich.\n\
             Bitte den Agenten zuerst installieren ('update-agent install-self' oder im Fenster\n\
             „Auf diesem PC installieren“) und danach von dort starten: {}",
            sys::installed_exe().display()
        );
    }
    let action = format!("\"{}\" update --yes", exe.display());
    let mut args = vec![
        "/Create", "/TN", TASK_NAME, "/TR", &action, "/ST", time, "/RL", "HIGHEST", "/F",
    ];
    match day {
        Some(d) => args.extend(["/SC", "WEEKLY", "/D", d]),
        None => args.extend(["/SC", "DAILY"]),
    }
    schtasks(&args).map(|_| ())
}

pub fn remove() -> Result<()> {
    schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]).map(|_| ())
}

/// Ist der geplante Task eingerichtet?
pub fn exists() -> bool {
    schtasks(&["/Query", "/TN", TASK_NAME]).is_ok()
}

pub fn show() -> Result<String> {
    schtasks(&["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
}
