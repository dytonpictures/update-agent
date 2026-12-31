//! Programm-Updates über Chocolatey (nur wenn installiert).

use crate::win::quellen::apps::{Installed, Source, Upgrade};
use crate::win::system::ps::CREATE_NO_WINDOW;
use crate::win::system::sys;
use anyhow::{bail, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Findet choco.exe, falls Chocolatey installiert ist.
///
/// Sicherheit: Der Pfad stammt NICHT aus der Umgebungsvariable des Benutzers
/// (die jeder ändern kann), sondern aus der systemweiten Variable in HKLM
/// bzw. dem Standardort unter ProgramData.
pub fn exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = machine_env("ChocolateyInstall") {
        candidates.push(PathBuf::from(dir).join("bin").join("choco.exe"));
    }
    candidates.push(sys::program_data().join(r"chocolatey\bin\choco.exe"));
    candidates.into_iter().find(|p| p.exists())
}

/// Liest eine systemweite Umgebungsvariable direkt aus der Registry (HKLM).
fn machine_env(name: &str) -> Option<String> {
    sys::reg_value(
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        name,
    )
}

#[cfg(test)]
use crate::win::system::sys::parse_reg_value;

/// Führt choco aus; gibt Exit-Code und (nur im stillen Modus) die Ausgabe zurück.
fn run(exe: &Path, args: &[&str], quiet: bool, timeout: Duration) -> Result<(Option<i32>, String)> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    if quiet {
        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = sys::output(&mut cmd, timeout, "choco")?;
        Ok((out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Ok((sys::status(&mut cmd, timeout, "choco")?.code(), String::new()))
    }
}

/// Letzte Zeile, die mit `ERROR:` beginnt (ohne Präfix) – Chocolateys eigener Fehlergrund.
pub fn last_error_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .filter_map(|l| l.trim().strip_prefix("ERROR:"))
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(String::from)
}

/// Exit-Code einordnen. 1641/3010 bedeuten "erfolgreich, Neustart nötig".
pub fn outcome(code: Option<i32>, output: &str) -> Result<Installed> {
    match code {
        Some(0) => Ok(Installed::Done),
        Some(1641 | 3010) => Ok(Installed::RebootRequired),
        Some(c) => bail!(last_error_line(output).unwrap_or_else(|| format!("Chocolatey-Fehlercode {c}"))),
        None => bail!("Chocolatey wurde abgebrochen (kein Exit-Code)"),
    }
}

/// Listet veraltete Pakete (ohne gesperrte/"gepinnte").
pub fn list_upgrades(exe: &Path) -> Result<Vec<Upgrade>> {
    let mut cmd = Command::new(exe);
    cmd.args(["outdated", "--limit-output", "--no-color"])
        .creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, QUERY_TIMEOUT, "choco")?;
    // Exit-Code ignorieren: choco meldet "Updates vorhanden" teils als Code 2.
    Ok(parse_outdated(&String::from_utf8_lossy(&out.stdout)))
}

/// Aktualisiert ein Paket ohne Downgrade.
pub fn upgrade(exe: &Path, id: &str, quiet: bool, version: Option<&str>) -> Result<Installed> {
    let mut args = vec!["upgrade", id, "-y", "--no-progress"];
    if let Some(v) = version {
        args.extend(["--version", v]);
    }
    let (code, out) = run(exe, &args, quiet, INSTALL_TIMEOUT)?;
    outcome(code, &out)
}

/// Alle Versionen eines Pakets aus den Chocolatey-Quellen.
pub fn list_versions(exe: &Path, id: &str) -> Result<Vec<String>> {
    let mut cmd = Command::new(exe);
    cmd.args([
        "search",
        id,
        "--exact",
        "--all-versions",
        "--limit-output",
        "--no-color",
    ])
    .creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, QUERY_TIMEOUT, "choco")?;
    Ok(parse_versions(&String::from_utf8_lossy(&out.stdout), id))
}

/// Installiert eine bestimmte Version, auch ältere (`--allow-downgrade`).
pub fn install_version(exe: &Path, id: &str, version: &str, quiet: bool) -> Result<Installed> {
    let (code, out) = run(
        exe,
        &[
            "upgrade",
            id,
            "--version",
            version,
            "--allow-downgrade",
            "-y",
            "--no-progress",
        ],
        quiet,
        INSTALL_TIMEOUT,
    )?;
    outcome(code, &out)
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
    fn parses_reg_value() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\...\\Environment\r\n    ChocolateyInstall    REG_SZ    C:\\ProgramData\\chocolatey\r\n\r\n";
        assert_eq!(
            parse_reg_value(text, "ChocolateyInstall").as_deref(),
            Some("C:\\ProgramData\\chocolatey")
        );
        let expand = "    ChocolateyInstall    REG_EXPAND_SZ    %ProgramData%\\chocolatey\n";
        assert_eq!(parse_reg_value(expand, "ChocolateyInstall"), None);
        assert_eq!(parse_reg_value("", "ChocolateyInstall"), None);
    }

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

    #[test]
    fn choco_outcomes() {
        assert_eq!(outcome(Some(0), "").unwrap(), Installed::Done);
        assert_eq!(outcome(Some(3010), "").unwrap(), Installed::RebootRequired);
        assert_eq!(outcome(Some(1641), "").unwrap(), Installed::RebootRequired);
        let e = outcome(
            Some(1),
            "Upgrading vlc\nERROR: Running [\"vlc.exe\"] was not successful. Exit code was '1603'.\nChocolatey upgraded 0/1 packages.\n",
        )
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            "Running [\"vlc.exe\"] was not successful. Exit code was '1603'."
        );
        assert_eq!(outcome(Some(1), "").unwrap_err().to_string(), "Chocolatey-Fehlercode 1");
        assert_eq!(
            outcome(None, "").unwrap_err().to_string(),
            "Chocolatey wurde abgebrochen (kein Exit-Code)"
        );
    }
}
