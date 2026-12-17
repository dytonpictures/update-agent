//! Gemeinsame Sicht auf Programm-Updates aus winget, Chocolatey und Office (Click-to-Run).

use crate::store::Config;
use crate::{choco, office, winget};
use anyhow::{Context, Result};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Winget,
    Choco,
    Office,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Winget => "winget",
            Source::Choco => "choco",
            Source::Office => "office",
        }
    }

    /// Chocolatey installiert nach C:\ProgramData und braucht daher Adminrechte.
    pub fn needs_admin(self) -> bool {
        self == Source::Choco
    }
}

/// Ergebnis einer erfolgreichen Installation. Ein Fehlschlag ist ein `Err` mit lesbarem Grund.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    Done,
    /// Installiert, wird aber erst nach einem Neustart wirksam.
    RebootRequired,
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
    pub office_available: bool,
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

    // Office (Click-to-Run) über Microsofts eigenen Weg; einen evtl. winget-Eintrag
    // für dasselbe Office nicht zusätzlich anbieten.
    let office_available = !cfg.disable_office && office::installed().is_some();
    if office_available {
        match office::check() {
            Ok(Some(o)) => {
                upgrades.retain(|u| !u.id.eq_ignore_ascii_case(office::ID));
                upgrades.push(o);
            }
            Ok(None) => upgrades.retain(|u| !u.id.eq_ignore_ascii_case(office::ID)),
            Err(e) => errors.push(format!("Office: {e:#}")),
        }
    }

    Found {
        upgrades,
        choco_available: choco_exe.is_some(),
        office_available,
        errors,
    }
}

/// Aktualisiert ein Paket über seine Quelle. `quiet` unterdrückt die Konsolenausgabe (GUI).
pub fn upgrade(u: &Upgrade, quiet: bool) -> Result<Installed> {
    match u.source {
        Source::Winget => winget::upgrade(&u.id, quiet),
        Source::Choco => {
            let exe = choco::exe().context("Chocolatey wurde nicht gefunden")?;
            choco::upgrade(&exe, &u.id, quiet)
        }
        Source::Office => office::update(&u.available, false, quiet),
    }
}

/// Alle installierbaren Versionen eines Pakets, neueste zuerst.
pub fn list_versions(u: &Upgrade) -> Result<Vec<String>> {
    let mut v = match u.source {
        Source::Winget => winget::list_versions(&u.id)?,
        Source::Choco => {
            let exe = choco::exe().context("Chocolatey wurde nicht gefunden")?;
            choco::list_versions(&exe, &u.id)?
        }
        Source::Office => office::list_versions()?,
    };
    v.sort_by(|a, b| compare_versions(b, a));
    v.dedup();
    Ok(v)
}

/// Installiert eine bestimmte Version (auch älter = Downgrade).
pub fn install_version(u: &Upgrade, version: &str, quiet: bool) -> Result<Installed> {
    match u.source {
        Source::Winget => winget::install_version(&u.id, version, quiet),
        Source::Choco => {
            let exe = choco::exe().context("Chocolatey wurde nicht gefunden")?;
            choco::install_version(&exe, &u.id, version, quiet)
        }
        Source::Office => office::update(version, true, quiet),
    }
}

/// Vergleicht Versionsnummern teilweise numerisch ("1.10" > "1.9").
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parts = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|p| !p.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).map_or("0", String::as_str);
        let y = pb.get(i).map_or("0", String::as_str);
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            _ => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// Pfeil von der installierten zur Zielversion: ↑ Update, ↓ Downgrade, = gleich.
pub fn arrow(from: &str, to: &str) -> &'static str {
    match compare_versions(to, from) {
        Ordering::Greater => "↑",
        Ordering::Less => "↓",
        Ordering::Equal => "=",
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
    let cid = norm(c.id.trim_end_matches(".install").trim_end_matches(".portable"));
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
    fn compares_versions_numerically() {
        assert_eq!(compare_versions("1.10", "1.9"), Ordering::Greater);
        assert_eq!(compare_versions("121.0", "120.0.1"), Ordering::Greater);
        assert_eq!(compare_versions("3.15.0", "3.15"), Ordering::Equal);
        assert_eq!(arrow("120.0", "121.0"), "↑");
        assert_eq!(arrow("121.0", "120.0"), "↓");
        assert_eq!(arrow("1.0", "1.0.0"), "=");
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
