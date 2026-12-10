//! Programm-Updates über Chocolatey (nur wenn installiert).

use crate::apps::{Source, Upgrade};
use crate::ps::CREATE_NO_WINDOW;
use anyhow::{Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Findet choco.exe, falls Chocolatey installiert ist.
pub fn exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os("ChocolateyInstall") {
        candidates.push(PathBuf::from(dir).join("bin").join("choco.exe"));
    }
    if let Some(pd) = std::env::var_os("ProgramData") {
        candidates.push(PathBuf::from(pd).join("chocolatey").join("bin").join("choco.exe"));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Listet veraltete Pakete (ohne gesperrte/"gepinnte").
pub fn list_upgrades(exe: &Path) -> Result<Vec<Upgrade>> {
    let out = Command::new(exe)
        .args(["outdated", "--limit-output", "--no-color"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("choco konnte nicht gestartet werden")?;
    // Exit-Code ignorieren: choco meldet "Updates vorhanden" teils als Code 2.
    Ok(parse_outdated(&String::from_utf8_lossy(&out.stdout)))
}

/// Aktualisiert ein Paket. Exit-Codes 1641/3010 bedeuten "erfolgreich, Neustart nötig".
pub fn upgrade(exe: &Path, id: &str, quiet: bool) -> Result<bool> {
    let mut cmd = Command::new(exe);
    cmd.args(["upgrade", id, "-y", "--no-progress"]);
    let code = if quiet {
        cmd.creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("choco konnte nicht gestartet werden")?
            .status
            .code()
    } else {
        cmd.status().context("choco konnte nicht gestartet werden")?.code()
    };
    Ok(matches!(code, Some(0 | 1641 | 3010)))
}

/// Alle Versionen eines Pakets aus den Chocolatey-Quellen.
pub fn list_versions(exe: &Path, id: &str) -> Result<Vec<String>> {
    let out = Command::new(exe)
        .args(["search", id, "--exact", "--all-versions", "--limit-output", "--no-color"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("choco konnte nicht gestartet werden")?;
    Ok(parse_versions(&String::from_utf8_lossy(&out.stdout), id))
}

/// Installiert eine bestimmte Version, auch ältere (`--allow-downgrade`).
pub fn install_version(exe: &Path, id: &str, version: &str, quiet: bool) -> Result<bool> {
    let mut cmd = Command::new(exe);
    cmd.args(["upgrade", id, "--version", version, "--allow-downgrade", "-y", "--no-progress"]);
    let code = if quiet {
        cmd.creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("choco konnte nicht gestartet werden")?
            .status
            .code()
    } else {
        cmd.status().context("choco konnte nicht gestartet werden")?.code()
    };
    Ok(matches!(code, Some(0 | 1641 | 3010)))
}

/// Format von `choco search -r --all-versions`: `name|version`
pub fn parse_versions(text: &str, id: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim().split_once('|'))
        .filter(|(name, _)| name.eq_ignore_ascii_case(id))
        .map(|(_, v)| v.to_string())
        .collect()
}

/// Format von `choco outdated -r`: `name|aktuell|verfügbar|gepinnt`
pub fn parse_outdated(text: &str) -> Vec<Upgrade> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.trim().split('|').collect();
            if parts.len() != 4 || parts[3].eq_ignore_ascii_case("true") || parts[0].is_empty() {
                return None;
            }
            Some(Upgrade {
                name: parts[0].to_string(),
                id: parts[0].to_string(),
                version: parts[1].to_string(),
                available: parts[2].to_string(),
                source: Source::Choco,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        let text = "firefox|121.0\nfirefox|120.0\nfirefox-nightly|122.0\n";
        assert_eq!(parse_versions(text, "firefox"), vec!["121.0", "120.0"]);
    }

    #[test]
    fn parses_outdated_and_skips_pinned() {
        let text = "Chocolatey v2.4.1\nfirefox|120.0|121.0|false\nnodejs|20.1.0|22.0.0|true\nvlc|3.0.20|3.0.21|false\n";
        let ups = parse_outdated(text);
        assert_eq!(ups.len(), 2);
        assert_eq!(ups[0].id, "firefox");
        assert_eq!(ups[1].available, "3.0.21");
        assert_eq!(ups[1].source, Source::Choco);
    }
}
