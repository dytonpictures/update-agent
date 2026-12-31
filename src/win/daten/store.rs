//! Konfiguration (Ausschlussliste) und Logdatei.

use crate::kern::konfig::{speichern, Schema};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Eigene Dateien schreiben – mit Adminrechten nur, wenn keine Verknüpfung auf dem Weg liegt
/// (`sys::safe_to_write`). Das gilt auch im privaten Datenordner.
pub fn write_file(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if !crate::win::system::sys::safe_to_write(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Verknüpfung im Pfad – mit Adminrechten wird hier nicht geschrieben",
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)
}

/// Umbenennen, mit derselben Prüfung wie `write_file` für Quelle und Ziel.
fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if !crate::win::system::sys::safe_to_write(from) || !crate::win::system::sys::safe_to_write(to) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Verknüpfung im Pfad – mit Adminrechten wird hier nicht umbenannt",
        ));
    }
    fs::rename(from, to)
}

pub fn config_path() -> PathBuf {
    super::ablage::datei("config.json")
}

pub fn log_path() -> PathBuf {
    super::ablage::datei("update-agent.log")
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    schema_version: Schema,
    #[serde(default)]
    pub show_on_start: bool,
    #[serde(default)]
    pub suche: crate::kern::suche::Regeln,
    /// winget-IDs, die nie automatisch aktualisiert werden.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Chocolatey ignorieren, auch wenn es installiert ist.
    #[serde(default)]
    pub disable_chocolatey: bool,
    /// Office (Click-to-Run) ignorieren, auch wenn es installiert ist.
    #[serde(default)]
    pub disable_office: bool,
    /// Keine Windows-Benachrichtigungen anzeigen.
    #[serde(default)]
    pub disable_notifications: bool,
    /// Keinen Wiederherstellungspunkt vor Updates mit Adminrechten anlegen.
    #[serde(default)]
    pub disable_restore_point: bool,
    /// Den Update-Agent NICHT automatisch über die automatischen Updates aktualisieren.
    #[serde(default)]
    pub disable_agent_auto_update: bool,
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = config_path();
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path)?;
        serde_json::from_str(&text).with_context(|| format!("Ungültige Konfiguration: {}", path.display()))
    }

    /// Erste Einrichtung und Upgrade von Einstellungen ohne Versionsangabe.
    pub fn vorbereiten() -> Result<()> {
        let path = config_path();
        if path.try_exists()? {
            let raw = fs::read(&path)?;
            let json: serde_json::Value = serde_json::from_slice(&raw)?;
            if json.get("schema_version").is_some() {
                serde_json::from_value::<Self>(json)?;
                return Ok(());
            }
        }
        Self::modify(|_| {})?;
        Ok(())
    }

    /// Lädt, ändert und speichert in einem Schritt. Ist die Datei beschädigt, wird
    /// NICHT überschrieben (sonst ginge die Ausschlussliste verloren) – stattdessen Fehler.
    pub fn modify(f: impl FnOnce(&mut Config)) -> Result<Config> {
        let path = config_path();
        let _lock = sperren(&path)?;
        let mut cfg = Self::load()?;
        f(&mut cfg);
        speichern(&path, &cfg)?;
        Ok(cfg)
    }

    pub fn is_excluded(&self, id: &str) -> bool {
        self.exclude.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}

/// Serialisiert Lesen, Ändern und Speichern zwischen GUI, Task und CLI. Windows
/// gibt die Sperre auch bei einem Absturz frei und entfernt die temporäre Datei.
fn sperren(path: &Path) -> Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let lock = path.with_added_extension("lock");
    if crate::win::system::sys::link_on_path(&lock).is_some() {
        anyhow::bail!("Verknüpfung im Sperrpfad");
    }
    fs::create_dir_all(path.parent().context("Ordner fehlt")?)?;
    for _ in 0..50 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(0x04000000) // FILE_FLAG_DELETE_ON_CLOSE
            .open(&lock)
        {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || e.raw_os_error() == Some(32) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            result => return Ok(result?),
        }
    }
    anyhow::bail!("Datei ist belegt: {}", path.display())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zustand {
    schema_version: Schema,
    pub report_id: Option<String>,
    pub pending_problem: Option<String>,
    last_version: Option<String>,
    last_search_unix: Option<u64>,
    failures: BTreeMap<String, u32>,
}

fn alt(name: &str) -> Option<String> {
    let path = super::ablage::bisher(name);
    if crate::win::system::sys::link_on_path(&path).is_some() {
        return None;
    }
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

impl Zustand {
    fn lesen(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self {
                schema_version: Schema,
                report_id: alt("report-id.txt"),
                pending_problem: alt("problem.txt"),
                last_version: alt("last-version.txt"),
                last_search_unix: fs::metadata(super::ablage::bisher("letzte-suche"))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
                failures: alt("failures.json")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
            }),
            Err(e) => Err(e.into()),
        }
    }

    pub fn aktuell() -> Self {
        Self::lesen(&super::ablage::datei("state.json")).unwrap_or_default()
    }

    pub fn aendern<T>(f: impl FnOnce(&mut Self) -> T) -> Result<T> {
        let path = super::ablage::datei("state.json");
        let _lock = sperren(&path)?;
        let mut status = Self::lesen(&path)?;
        let result = f(&mut status);
        speichern(&path, &status)?;
        Ok(result)
    }
}

pub fn letzte_suche() -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(Zustand::aktuell().last_search_unix?))
}

pub fn suche_merken() {
    let _ = Zustand::aendern(|s| {
        s.last_search_unix = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
    });
}

/// Vorherige Version, wenn seitdem auf eine neuere aktualisiert wurde – sonst `None`
/// (Erstinstallation, gleiche Version oder Downgrade).
pub fn version_change(previous: Option<&str>, current: &str) -> Option<String> {
    let prev = previous?.trim();
    (!prev.is_empty() && crate::win::quellen::apps::compare_versions(current, prev) == std::cmp::Ordering::Greater)
        .then(|| prev.to_string())
}

/// Liest die zuletzt gestartete Version, merkt sich die aktuelle und meldet einen Wechsel.
pub fn note_running_version(current: &str) -> Option<String> {
    Zustand::aendern(|s| version_change(s.last_version.replace(current.to_owned()).as_deref(), current))
        .ok()
        .flatten()
}

pub fn failure_counts() -> BTreeMap<String, u32> {
    Zustand::aktuell().failures
}

/// Erfolge setzen den Zähler zurück.
pub fn record_result(id: &str, ok: bool) -> u32 {
    Zustand::aendern(|s| {
        if ok {
            s.failures.remove(id);
            0
        } else {
            let n = s.failures.entry(id.to_owned()).or_default();
            *n = n.saturating_add(1);
            *n
        }
    })
    .unwrap_or(0)
}

/// Ab dieser Größe wird das Log nach `update-agent.log.1` verschoben (eine Generation).
const LOG_MAX_BYTES: u64 = 1024 * 1024;

/// Schreibt eine Zeile mit Zeitstempel ins Log (Fehler beim Loggen werden ignoriert).
pub fn log(msg: &str) {
    let path = log_path();
    // Mit Adminrechten nie durch eine Verknüpfung hindurch (sonst Schreiben in fremde Dateien).
    if !crate::win::system::sys::safe_to_write(&path) {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
        let _ = rename_file(&path, &path.with_extension("log.1"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let ts = crate::win::system::sys::local_now().stamp();
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profil_uebernimmt_alte_einstellungen_aber_keinen_kanal() {
        let cfg: Config = serde_json::from_str(r#"{"exclude":["Firefox"],"show_on_start":true}"#).unwrap();
        assert!(cfg.is_excluded("firefox"));
        assert!(cfg.show_on_start);
        assert_eq!(serde_json::to_value(cfg).unwrap()["schema_version"], 1);
        assert!(serde_json::from_str::<Config>(r#"{"schema_version":2}"#).is_err());
        assert!(serde_json::from_str::<Config>(r#"{"channel":"beta"}"#).is_err());
    }

    #[test]
    fn zustand_bleibt_von_einstellungen_getrennt() {
        let status = Zustand {
            last_search_unix: Some(1234),
            pending_problem: Some("Test".to_owned()),
            ..Default::default()
        };
        let json = serde_json::to_string(&status).unwrap();
        let gelesen: Zustand = serde_json::from_str(&json).unwrap();
        assert_eq!(gelesen.last_search_unix, Some(1234));
        assert_eq!(gelesen.pending_problem.as_deref(), Some("Test"));
        assert!(serde_json::from_str::<Config>(&json).is_err());
    }

    #[test]
    fn detects_version_change() {
        assert_eq!(version_change(None, "0.4.0"), None);
        assert_eq!(version_change(Some("0.4.0"), "0.4.0"), None);
        assert_eq!(version_change(Some("0.3.0\r\n"), "0.4.0").as_deref(), Some("0.3.0"));
        assert_eq!(version_change(Some("0.5.0"), "0.4.0"), None); // Downgrade: keine Erfolgsmeldung
    }
}
