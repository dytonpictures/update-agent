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

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn is_excluded(&self, id: &str) -> bool {
        self.exclude.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}

/// Schreibt eine Zeile mit Zeitstempel ins Log (Fehler beim Loggen werden ignoriert).
pub fn log(msg: &str) {
    let path = log_path();
    let _ = fs::create_dir_all(path.parent().unwrap());
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}
