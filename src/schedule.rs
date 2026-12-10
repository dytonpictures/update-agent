//! Geplanter Task über die Windows-Aufgabenplanung (schtasks).

use crate::ps::CREATE_NO_WINDOW;
use anyhow::{bail, Context, Result};
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const TASK_NAME: &str = "UpdateAgent";

fn schtasks(args: &[&str]) -> Result<String> {
    let out = Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("schtasks konnte nicht gestartet werden")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("schtasks ist fehlgeschlagen (als Administrator ausführen?): {}", err.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Legt einen täglichen (oder wöchentlichen, wenn `day` gesetzt ist) Task an.
pub fn create(time: &str, day: Option<&str>) -> Result<()> {
    let exe = std::env::current_exe()?;
    let action = format!("\"{}\" update --yes", exe.display());
    let mut args = vec!["/Create", "/TN", TASK_NAME, "/TR", &action, "/ST", time, "/RL", "HIGHEST", "/F"];
    match day {
        Some(d) => args.extend(["/SC", "WEEKLY", "/D", d]),
        None => args.extend(["/SC", "DAILY"]),
    }
    schtasks(&args).map(|_| ())
}

pub fn remove() -> Result<()> {
    schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]).map(|_| ())
}

pub fn show() -> Result<String> {
    schtasks(&["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
}
