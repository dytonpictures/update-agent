//! Konfiguration (Ausschlussliste) und Logdatei.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

fn dir(env_var: &str) -> PathBuf {
    let base = std::env::var_os(env_var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("update-agent")
}

pub fn config_path() -> PathBuf {
    dir("APPDATA").join("config.json")
}

pub fn log_path() -> PathBuf {
    dir("LOCALAPPDATA").join("update-agent.log")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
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
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path)?;
        serde_json::from_str(&text).with_context(|| format!("Ungültige Konfiguration: {}", path.display()))
    }

    /// Speichert atomar: erst in eine temporäre Datei, dann umbenennen.
    /// So bleibt bei Absturz oder Stromausfall nie eine halb geschriebene Datei zurück.
    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, &path).context("Konfiguration konnte nicht gespeichert werden")?;
        Ok(())
    }

    /// Lädt, ändert und speichert in einem Schritt. Ist die Datei beschädigt, wird
    /// NICHT überschrieben (sonst ginge die Ausschlussliste verloren) – stattdessen Fehler.
    pub fn modify(f: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut cfg = Self::load()?;
        f(&mut cfg);
        cfg.save()?;
        Ok(cfg)
    }

    pub fn is_excluded(&self, id: &str) -> bool {
        self.exclude.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}

/// Zuletzt gestartete Agent-Version (für die Meldung "wurde aktualisiert").
pub fn last_version_path() -> PathBuf {
    dir("LOCALAPPDATA").join("last-version.txt")
}

/// Vorherige Version, wenn seitdem auf eine neuere aktualisiert wurde – sonst `None`
/// (Erstinstallation, gleiche Version oder Downgrade).
pub fn version_change(previous: Option<&str>, current: &str) -> Option<String> {
    let prev = previous?.trim();
    (!prev.is_empty() && crate::apps::compare_versions(current, prev) == std::cmp::Ordering::Greater)
        .then(|| prev.to_string())
}

/// Liest die zuletzt gestartete Version, merkt sich die aktuelle und meldet einen Wechsel.
pub fn note_running_version(current: &str) -> Option<String> {
    let path = last_version_path();
    let previous = fs::read_to_string(&path).ok();
    if previous.as_deref().map(str::trim) != Some(current) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, current);
    }
    version_change(previous.as_deref(), current)
}

fn failures_path() -> PathBuf {
    dir("LOCALAPPDATA").join("failures.json")
}

/// Wie oft ist jedes Paket zuletzt hintereinander fehlgeschlagen? (Paket-ID → Anzahl)
pub fn failure_counts() -> std::collections::BTreeMap<String, u32> {
    fs::read_to_string(failures_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Ergebnis merken: Erfolg setzt den Zähler zurück, Fehler erhöht ihn. Gibt den neuen Stand zurück.
/// Fehler beim Speichern werden ignoriert – das ist nur ein Hinweis-Zähler.
pub fn record_result(id: &str, ok: bool) -> u32 {
    let mut map = failure_counts();
    let count = if ok {
        map.remove(id);
        0
    } else {
        let c = map.entry(id.to_string()).or_insert(0);
        *c += 1;
        *c
    };
    let path = failures_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&map) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
    count
}

/// Ab dieser Größe wird das Log nach `update-agent.log.1` verschoben (eine Generation).
const LOG_MAX_BYTES: u64 = 1024 * 1024;

/// Schreibt eine Zeile mit Zeitstempel ins Log (Fehler beim Loggen werden ignoriert).
pub fn log(msg: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let ts = crate::sys::local_now().stamp();
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_version_change() {
        assert_eq!(version_change(None, "0.4.0"), None);
        assert_eq!(version_change(Some("0.4.0"), "0.4.0"), None);
        assert_eq!(version_change(Some("0.3.0\r\n"), "0.4.0").as_deref(), Some("0.3.0"));
        assert_eq!(version_change(Some("0.5.0"), "0.4.0"), None); // Downgrade: keine Erfolgsmeldung
    }
}
