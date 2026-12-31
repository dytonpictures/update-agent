//! Programm-Updates über winget.

use crate::win::quellen::apps::{Installed, Source, Upgrade};
use crate::win::system::ps::CREATE_NO_WINDOW;
use crate::win::system::sys;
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

/// Paketliste von Windows (nur von Administratoren beschreibbar).
const PACKAGES_KEY: &str =
    r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\PackageRepository\Packages";
/// Herausgeber-Kennung von Microsoft im Paketnamen.
const PUBLISHER_ID: &str = "8wekyb3d8bbwe";

/// Neuestes App-Installer-Paket (enthält winget.exe) für die Architektur: Name der Form
/// `Microsoft.DesktopAppInstaller_<Version>_<Architektur>__8wekyb3d8bbwe`. Sprach-/Bündelpakete
/// (`neutral`) und Namen mit fremden Zeichen zählen nicht – der Name wird Teil eines Pfads.
pub fn pick_package(names: &[String], arch: &str) -> Option<String> {
    names
        .iter()
        .filter_map(|n| {
            let rest = n.strip_prefix("Microsoft.DesktopAppInstaller_")?;
            let rest = rest.strip_suffix(&format!("__{PUBLISHER_ID}"))?;
            let (version, a) = rest.split_once('_')?;
            let ok = a == arch && !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.');
            ok.then(|| (version.to_string(), n.clone()))
        })
        .max_by(|(a, _), (b, _)| crate::win::quellen::apps::compare_versions(a, b))
        .map(|(_, n)| n)
}

/// winget im geschützten Paketordner `Program Files\WindowsApps` – für Läufe mit Adminrechten.
fn protected_exe() -> Result<PathBuf> {
    let names = sys::hklm_subkeys(PACKAGES_KEY);
    let native = crate::kern::ota::native_arch();
    let package = pick_package(&names, native)
        .or_else(|| (native == "arm64").then(|| pick_package(&names, "x64")).flatten())
        .context("winget (App Installer) ist für alle Benutzer nicht installiert")?;
    let p = sys::program_files()
        .join("WindowsApps")
        .join(package)
        .join("winget.exe");
    if !p.is_file() {
        anyhow::bail!("winget nicht gefunden: {}", p.display());
    }
    Ok(p)
}

/// Ohne Adminrechte: der App-Alias im lokalen App-Ordner des Benutzers (Pfad über die Windows-API,
/// nicht über PATH). MIT Adminrechten nie von dort – den Alias kann jedes Programm des Benutzers
/// austauschen, und der automatische Lauf würde es dann mit Adminrechten starten.
pub(crate) fn exe() -> Result<PathBuf> {
    if sys::is_admin() {
        return protected_exe();
    }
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

/// Neustart nötig, um die Installation abzuschließen (APPINSTALLER_CLI_ERROR_INSTALL_REBOOT_REQUIRED_TO_FINISH).
const REBOOT_REQUIRED_TO_FINISH: u32 = 0x8A15_0109;
/// Neustart wurde vom Installer bereits eingeleitet (APPINSTALLER_CLI_ERROR_INSTALL_REBOOT_INITIATED).
const REBOOT_INITIATED: u32 = 0x8A15_010B;

/// winget meldet Fehler als HRESULT; der Prozess-Exit-Code ist dessen vorzeichenbehaftete Form.
pub fn hresult(code: i32) -> u32 {
    code as u32
}

/// Exit-Code einordnen: Erfolg (ggf. mit Neustart) oder der HRESULT des Fehlers (`0` = kein Exit-Code).
pub fn classify(code: Option<i32>) -> std::result::Result<Installed, u32> {
    match code.map(hresult) {
        Some(0) => Ok(Installed::Done),
        Some(REBOOT_REQUIRED_TO_FINISH | REBOOT_INITIATED) => Ok(Installed::RebootRequired),
        Some(c) => Err(c),
        None => Err(0),
    }
}

/// Beschreibung aus `winget error --input <code>`: erste Zeile ist Code/Symbol, die zweite der Text.
/// Nur gültig, wenn die erste Zeile genau diesen Code nennt – sonst (z. B. älteres winget ohne
/// `error`-Befehl, das Kopfzeilen ausgibt) `None`.
pub fn parse_error_text(text: &str, code: u32) -> Option<String> {
    let mut lines = text
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l).trim())
        .filter(|l| !l.is_empty());
    let first = lines.next()?.to_ascii_lowercase();
    if !first.starts_with(&format!("0x{code:08x}")) {
        return None;
    }
    lines.next().map(String::from)
}

/// Lesbarer Grund für einen winget-Fehlercode – winget erklärt seine Codes selbst (lokalisiert).
fn describe(code: u32) -> String {
    if code == 0 {
        return "winget wurde abgebrochen (kein Exit-Code)".into();
    }
    let hex = format!("0x{code:08X}");
    captured(&["error", "--input", &hex], QUERY_TIMEOUT)
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| parse_error_text(&String::from_utf8_lossy(&out.stdout), code))
        .map(|text| format!("{text} ({hex})"))
        .unwrap_or_else(|| format!("winget-Fehlercode {hex}"))
}

/// Installation ausführen; `quiet = false` zeigt die winget-Ausgabe im Terminal.
fn install_run(args: &[&str], quiet: bool) -> Result<Installed> {
    let code = if quiet {
        captured(args, INSTALL_TIMEOUT)?.status.code()
    } else {
        let mut cmd = Command::new(exe()?);
        cmd.args(args);
        sys::status(&mut cmd, INSTALL_TIMEOUT, "winget")?.code()
    };
    classify(code).map_err(|c| anyhow::anyhow!(describe(c)))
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
pub fn upgrade(id: &str, quiet: bool, version: Option<&str>) -> Result<Installed> {
    let mut args = vec!["upgrade", "--id", id];
    if let Some(v) = version {
        args.extend(["--version", v]);
    }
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
pub fn install_version(id: &str, version: &str, quiet: bool) -> Result<Installed> {
    let mut args = vec!["install", "--id", id, "--version", version, "--force"];
    args.extend(UPGRADE_ARGS);
    install_run(&args, quiet)
}

/// Parst `winget show --versions`: Überschrift, Strichlinie, dann eine Version pro Zeile.
pub fn parse_versions(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).collect();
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
    let lines: Vec<&str> = text.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).collect();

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
    fn picks_newest_app_installer_package_for_arch() {
        let names: Vec<String> = [
            "Microsoft.DesktopAppInstaller_1.30.320.0_neutral_split.language-de_8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_1.9.25200.0_x64__8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_2026.1205.334.0_neutral_~_8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_1.31.0.0_arm64__8wekyb3d8bbwe",
            // fremder Herausgeber und Pfadtricks zählen nicht
            "Microsoft.DesktopAppInstaller_9.0.0.0_x64__abcdefghijklm",
            r"Microsoft.DesktopAppInstaller_9.0.0.0\..\x_x64__8wekyb3d8bbwe",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            pick_package(&names, "x64").as_deref(),
            Some("Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe")
        );
        assert_eq!(
            pick_package(&names, "arm64").as_deref(),
            Some("Microsoft.DesktopAppInstaller_1.31.0.0_arm64__8wekyb3d8bbwe")
        );
        assert_eq!(pick_package(&[], "x64"), None);
    }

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

    #[test]
    fn hresult_from_negative_exit_code() {
        assert_eq!(hresult(-1978335189), 0x8A15002B);
    }

    #[test]
    fn classifies_reboot_as_success() {
        assert_eq!(classify(Some(0)), Ok(Installed::Done));
        assert_eq!(classify(Some(0x8A150109u32 as i32)), Ok(Installed::RebootRequired));
        assert_eq!(classify(Some(0x8A15010Bu32 as i32)), Ok(Installed::RebootRequired));
        assert_eq!(classify(Some(0x8A150101u32 as i32)), Err(0x8A150101));
        assert_eq!(classify(None), Err(0));
    }

    #[test]
    fn parses_winget_error_output() {
        let t = "0x8a150101 : APPINSTALLER_CLI_ERROR_INSTALL_PACKAGE_IN_USE\r\nDie Anwendung wird zurzeit ausgeführt. Beenden Sie die Anwendung, und versuchen Sie es noch mal.\r\n";
        assert_eq!(
            parse_error_text(t, 0x8A150101).as_deref(),
            Some("Die Anwendung wird zurzeit ausgeführt. Beenden Sie die Anwendung, und versuchen Sie es noch mal.")
        );
        assert_eq!(
            parse_error_text("0x00000643\nSchwerwiegender Fehler bei der Installation.\n", 0x643).as_deref(),
            Some("Schwerwiegender Fehler bei der Installation.")
        );
        assert_eq!(parse_error_text("", 1), None);
        assert_eq!(parse_error_text("0x8a150101 : SYMBOL\n", 0x8A150101), None);
    }

    #[test]
    fn ignores_output_without_matching_code() {
        // Älteres winget ohne "error"-Befehl: Kopfzeilen statt einer Erklärung.
        let old = "Windows-Paket-Manager v1.4.10173\n© 2023 Microsoft. Alle Rechte vorbehalten.\n\nNicht erkannter Befehl: 'error'\n";
        assert_eq!(parse_error_text(old, 0x8A150101), None);
        // Erklärung für einen anderen Code gehört nicht zu diesem Fehler.
        assert_eq!(
            parse_error_text("0x8a150102 : SYMBOL\nAndere Installation läuft.\n", 0x8A150101),
            None
        );
    }
}
