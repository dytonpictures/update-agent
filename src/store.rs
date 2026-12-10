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
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}
