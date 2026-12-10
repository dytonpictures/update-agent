//! Gemeinsame Sicht auf Programm-Updates aus winget und Chocolatey.

use crate::store::Config;
use crate::{choco, winget};
use anyhow::{Context, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Winget,
    Choco,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Winget => "winget",
            Source::Choco => "choco",
        }
    }

    /// Chocolatey installiert nach C:\ProgramData und braucht daher Adminrechte.
    pub fn needs_admin(self) -> bool {
        self == Source::Choco
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Upgrade {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: Source,
}

pub struct Found {
    pub upgrades: Vec<Upgrade>,
    pub choco_available: bool,
    pub errors: Vec<String>,
}

/// Sucht Updates in allen verfügbaren Paketquellen. Fehler einer Quelle stoppen die andere nicht.
pub fn find(cfg: &Config) -> Found {
    let mut errors = Vec::new();

    let wg = winget::list_upgrades().unwrap_or_else(|e| {
        errors.push(format!("winget: {e:#}"));
        Vec::new()
    });

    let choco_exe = if cfg.disable_chocolatey { None } else { choco::exe() };
    let ch = match &choco_exe {
        Some(exe) => choco::list_upgrades(exe).unwrap_or_else(|e| {
            errors.push(format!("Chocolatey: {e:#}"));
            Vec::new()
        }),
        None => Vec::new(),
    };

    // Programme, die Chocolatey verwaltet, nicht zusätzlich über winget aktualisieren.
    let mut upgrades: Vec<Upgrade> = wg
        .into_iter()
        .filter(|w| !ch.iter().any(|c| same_package(w, c)))
        .collect();
    upgrades.extend(ch);

    Found {
        upgrades,
        choco_available: choco_exe.is_some(),
        errors,
    }
}

/// Aktualisiert ein Paket über seine Quelle. `quiet` unterdrückt die Konsolenausgabe (GUI).
pub fn upgrade(u: &Upgrade, quiet: bool) -> Result<bool> {
    match u.source {
        Source::Winget if quiet => winget::upgrade_captured(&u.id),
        Source::Winget => winget::upgrade(&u.id),
        Source::Choco => {
            let exe = choco::exe().context("Chocolatey wurde nicht gefunden")?;
            choco::upgrade(&exe, &u.id, quiet)
        }
    }
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Heuristik: Ist der winget-Eintrag dasselbe Programm wie das Chocolatey-Paket?
/// (z. B. winget "Mozilla.Firefox" ~ choco "firefox", "7zip.7zip" ~ "7zip.install")
pub fn same_package(w: &Upgrade, c: &Upgrade) -> bool {
    let cid = norm(
        c.id.trim_end_matches(".install")
            .trim_end_matches(".portable"),
    );
    if cid.len() < 3 {
        return false;
    }
    let last = w.id.rsplit('.').next().unwrap_or(&w.id);
    if norm(&w.id) == cid || norm(last) == cid {
        return true;
    }
    // Gleiche Wörter in anderer Reihenfolge, z. B. "Visual Studio Build Tools 2026"
    // ~ "visualstudio2026buildtools": gleiche Zeichen, nur umsortiert.
    let name = norm(&w.name);
    cid.len() >= 8 && name.len() == cid.len() && sorted(&name) == sorted(&cid)
}

fn sorted(s: &str) -> Vec<char> {
    let mut v: Vec<char> = s.chars().collect();
    v.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(id: &str, source: Source) -> Upgrade {
        Upgrade {
            name: id.into(),
            id: id.into(),
            version: "1".into(),
            available: "2".into(),
            source,
        }
    }

    #[test]
    fn matches_same_program() {
        let c = |id| up(id, Source::Choco);
        let w = |id| up(id, Source::Winget);
        assert!(same_package(&w("Mozilla.Firefox"), &c("firefox")));
        assert!(same_package(&w("7zip.7zip"), &c("7zip.install")));
        assert!(same_package(&w("Google.Chrome"), &c("googlechrome")));
        assert!(!same_package(&w("GitHub.GitHubDesktop"), &c("git")));

        let mut vs = w("Microsoft.VisualStudio.BuildTools");
        vs.name = "Visual Studio Build Tools 2026".into();
        assert!(same_package(&vs, &c("visualstudio2026buildtools")));
    }
}
