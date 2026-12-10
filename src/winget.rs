//! Programm-Updates über winget.

use crate::apps::{Source, Upgrade};
use crate::ps::CREATE_NO_WINDOW;
use crate::sys;
use anyhow::{Context, Result};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const UPGRADE_ARGS: [&str; 5] = [
    "--exact",
    "--silent",
    "--accept-package-agreements",
    "--accept-source-agreements",
    "--disable-interactivity",
];

/// Zeitlimits: Abfragen sind schnell, Installationen (z. B. Visual Studio) können lange dauern.
const QUERY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// winget liegt als App-Alias im lokalen App-Ordner des Benutzers.
/// Der Pfad wird über die Windows-API ermittelt, nicht über PATH.
fn exe() -> Result<PathBuf> {
    let p = sys::local_app_data()
        .context("Lokaler App-Ordner nicht ermittelbar")?
        .join(r"Microsoft\WindowsApps\winget.exe");
    if !p.exists() {
        anyhow::bail!("winget nicht gefunden – ist der 'App Installer' aus dem Microsoft Store installiert?");
    }
    Ok(p)
}

/// Ausgabe abfangen (für Listen und die Oberfläche).
fn captured(args: &[&str], timeout: Duration) -> Result<std::process::Output> {
    let mut cmd = Command::new(exe()?);
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    sys::output(&mut cmd, timeout, "winget")
}

/// Installation ausführen; `quiet = false` zeigt die winget-Ausgabe im Terminal.
fn install_run(args: &[&str], quiet: bool) -> Result<bool> {
    if quiet {
        return Ok(captured(args, INSTALL_TIMEOUT)?.status.success());
    }
    let mut cmd = Command::new(exe()?);
    cmd.args(args);
    Ok(sys::status(&mut cmd, INSTALL_TIMEOUT, "winget")?.success())
}

/// Listet alle Programme auf, für die winget ein Update kennt.
pub fn list_upgrades() -> Result<Vec<Upgrade>> {
    let out = captured(
        &["upgrade", "--accept-source-agreements", "--disable-interactivity"],
        QUERY_TIMEOUT,
    )?;
    // winget liefert auch bei "keine Updates" teils einen Fehlercode, daher nur die Ausgabe parsen.
    Ok(parse_table(&String::from_utf8_lossy(&out.stdout)))
}

/// Aktualisiert ein Paket still. `quiet` unterdrückt die Ausgabe (Oberfläche).
pub fn upgrade(id: &str, quiet: bool) -> Result<bool> {
    let mut args = vec!["upgrade", "--id", id];
    args.extend(UPGRADE_ARGS);
    install_run(&args, quiet)
}

/// Alle Versionen, die winget für ein Paket kennt.
pub fn list_versions(id: &str) -> Result<Vec<String>> {
    let out = captured(
        &[
            "show",
            "--id",
            id,
            "--exact",
            "--versions",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
        QUERY_TIMEOUT,
    )?;
    Ok(parse_versions(&String::from_utf8_lossy(&out.stdout)))
}

/// Installiert eine bestimmte Version (`--force` erlaubt auch ältere Versionen).
pub fn install_version(id: &str, version: &str, quiet: bool) -> Result<bool> {
    let mut args = vec!["install", "--id", id, "--version", version, "--force"];
    args.extend(UPGRADE_ARGS);
    install_run(&args, quiet)
}

/// Parst `winget show --versions`: Überschrift, Strichlinie, dann eine Version pro Zeile.
pub fn parse_versions(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l))
        .collect();
    let Some(sep) = lines
        .iter()
        .position(|l| l.trim().len() >= 3 && l.trim().chars().all(|c| c == '-'))
    else {
        return Vec::new();
    };
    lines[sep + 1..]
        .iter()
        .map(|l| l.trim())
        .take_while(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Parst die Tabellen-Ausgabe von `winget upgrade` (sprachunabhängig über die Spaltenpositionen).
pub fn parse_table(text: &str) -> Vec<Upgrade> {
    // Fortschrittsanzeigen werden mit '\r' überschrieben – nur das letzte Segment zählt.
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l))
        .collect();

    let Some(sep) = lines
        .iter()
        .position(|l| l.trim().len() > 10 && l.trim().chars().all(|c| c == '-'))
    else {
        return Vec::new();
    };
    if sep == 0 {
        return Vec::new();
    }

    let header: Vec<char> = lines[sep - 1].chars().collect();
    let starts: Vec<usize> = (0..header.len())
        .filter(|&i| header[i] != ' ' && (i == 0 || header[i - 1] == ' '))
        .collect();
    if starts.len() < 4 {
        return Vec::new();
    }

    let mut result = Vec::new();
    for line in &lines[sep + 1..] {
        if line.trim().is_empty() {
            break; // Ende der ersten Tabelle
        }
        let chars: Vec<char> = line.chars().collect();
        if chars.len() <= starts[3] {
            break; // Zusammenfassungszeile ("5 Aktualisierungen verfügbar.")
        }
        let col = |k: usize| -> String {
            let s = starts[k];
            let e = starts.get(k + 1).copied().unwrap_or(chars.len()).min(chars.len());
            if s >= e {
                String::new()
            } else {
                chars[s..e].iter().collect::<String>().trim().to_string()
            }
        };
        let id = col(1);
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        result.push(Upgrade {
            name: col(0),
            id,
            version: col(2),
            available: col(3),
            source: Source::Winget,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_german_output() {
        let text = "   - \r   \\ \r\
Name                 ID                    Version   Verfügbar Quelle\n\
--------------------------------------------------------------------\n\
Mozilla Firefox (x64) Mozilla.Firefox      120.0     121.0     winget\n\
7-Zip 23.01 (x64)    7zip.7zip             23.01     24.08     winget\n\
2 Aktualisierungen verfügbar.\n";
        let ups = parse_table(text);
        assert_eq!(ups.len(), 2);
        assert_eq!(ups[1].id, "7zip.7zip");
        assert_eq!(ups[1].version, "23.01");
        assert_eq!(ups[1].available, "24.08");
    }

    #[test]
    fn parses_versions() {
        let text = "Gefunden Mozilla Firefox [Mozilla.Firefox]\nVersion\n-------\n121.0\n120.0.1\n120.0\n";
        assert_eq!(parse_versions(text), vec!["121.0", "120.0.1", "120.0"]);
    }

    #[test]
    fn empty_when_no_table() {
        assert!(parse_table("Es wurde kein installiertes Paket gefunden.").is_empty());
    }
}
