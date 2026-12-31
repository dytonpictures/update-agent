//! Konfiguration (Ausschlussliste) und Logdatei.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

fn dir(env_var: &str) -> PathBuf {
    // Ohne Umgebungsvariable nie ins aktuelle Verzeichnis (mit Adminrechten oft System32).
    let base = std::env::var_os(env_var)
        .map(PathBuf::from)
        .or_else(crate::win::system::sys::local_app_data)
        .unwrap_or_else(std::env::temp_dir);
    base.join("update-agent")
}

/// Eigene Dateien schreiben â€“ mit Adminrechten nur, wenn keine VerknÃ¼pfung auf dem Weg liegt
/// (`sys::safe_to_write`). Der Ordner liegt im Benutzerprofil, das jedes Programm des Benutzers
/// umbiegen kÃ¶nnte.
pub fn write_file(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if !crate::win::system::sys::safe_to_write(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "VerknÃ¼pfung im Pfad â€“ mit Adminrechten wird hier nicht geschrieben",
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)
}

/// Umbenennen, mit derselben PrÃ¼fung wie `write_file` fÃ¼r Quelle und Ziel.
fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if !crate::win::system::sys::safe_to_write(from) || !crate::win::system::sys::safe_to_write(to) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "VerknÃ¼pfung im Pfad â€“ mit Adminrechten wird hier nicht umbenannt",
        ));
    }
    fs::rename(from, to)
}

pub fn config_path() -> PathBuf {
    dir("APPDATA").join("config.json")
}

pub fn log_path() -> PathBuf {
    dir("LOCALAPPDATA").join("update-agent.log")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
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
    /// Den Update-Agent NICHT automatisch Ã¼ber die automatischen Updates aktualisieren.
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
        serde_json::from_str(&text).with_context(|| format!("UngÃ¼ltige Konfiguration: {}", path.display()))
    }

    /// Speichert atomar: erst in eine temporÃ¤re Datei, dann umbenennen.
    /// So bleibt bei Absturz oder Stromausfall nie eine halb geschriebene Datei zurÃ¼ck.
    pub fn save(&self) -> Result<()> {
        let path = config_path();
        let tmp = path.with_extension("json.tmp");
        write_file(&tmp, serde_json::to_string_pretty(self)?)?;
        rename_file(&tmp, &path).context("Konfiguration konnte nicht gespeichert werden")?;
        Ok(())
    }

    /// LÃ¤dt, Ã¤ndert und speichert in einem Schritt. Ist die Datei beschÃ¤digt, wird
    /// NICHT Ã¼berschrieben (sonst ginge die Ausschlussliste verloren) â€“ stattdessen Fehler.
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

/// Zuletzt gestartete Agent-Version (fÃ¼r die Meldung "wurde aktualisiert").
pub fn last_version_path() -> PathBuf {
    dir("LOCALAPPDATA").join("last-version.txt")
}

/// Vorherige Version, wenn seitdem auf eine neuere aktualisiert wurde â€“ sonst `None`
/// (Erstinstallation, gleiche Version oder Downgrade).
pub fn version_change(previous: Option<&str>, current: &str) -> Option<String> {
    let prev = previous?.trim();
    (!prev.is_empty() && crate::win::quellen::apps::compare_versions(current, prev) == std::cmp::Ordering::Greater)
        .then(|| prev.to_string())
}

/// Liest die zuletzt gestartete Version, merkt sich die aktuelle und meldet einen Wechsel.
pub fn note_running_version(current: &str) -> Option<String> {
    let path = last_version_path();
    let previous = fs::read_to_string(&path).ok();
    if previous.as_deref().map(str::trim) != Some(current) {
        let _ = write_file(&path, current);
    }
    version_change(previous.as_deref(), current)
}

fn failures_path() -> PathBuf {
    dir("LOCALAPPDATA").join("failures.json")
}

/// Wie oft ist jedes Paket zuletzt hintereinander fehlgeschlagen? (Paket-ID â†’ Anzahl)
pub fn failure_counts() -> std::collections::BTreeMap<String, u32> {
    fs::read_to_string(failures_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Ergebnis merken: Erfolg setzt den ZÃ¤hler zurÃ¼ck, Fehler erhÃ¶ht ihn. Gibt den neuen Stand zurÃ¼ck.
/// Fehler beim Speichern werden ignoriert â€“ das ist nur ein Hinweis-ZÃ¤hler.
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
    if let Ok(text) = serde_json::to_string_pretty(&map) {
        let tmp = path.with_extension("json.tmp");
        if write_file(&tmp, text).is_ok() {
            let _ = rename_file(&tmp, &path);
        }
    }
    count
}

/// Ab dieser GrÃ¶ÃŸe wird das Log nach `update-agent.log.1` verschoben (eine Generation).
const LOG_MAX_BYTES: u64 = 1024 * 1024;

/// Schreibt eine Zeile mit Zeitstempel ins Log (Fehler beim Loggen werden ignoriert).
pub fn log(msg: &str) {
    let path = log_path();
    // Mit Adminrechten nie durch eine VerknÃ¼pfung hindurch (sonst Schreiben in fremde Dateien).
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
    fn detects_version_change() {
        assert_eq!(version_change(None, "0.4.0"), None);
        assert_eq!(version_change(Some("0.4.0"), "0.4.0"), None);
        assert_eq!(version_change(Some("0.3.0\r\n"), "0.4.0").as_deref(), Some("0.3.0"));
        assert_eq!(version_change(Some("0.5.0"), "0.4.0"), None); // Downgrade: keine Erfolgsmeldung
    }
}
