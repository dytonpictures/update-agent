//! Snap-Pakete (bei Ubuntu vorinstalliert, bei Linux Mint meist gesperrt).

use super::als_updates;
use crate::kern::ablauf::{erst_zusammen_dann_einzeln, Ergebnis};
use crate::kern::quelle::Quelle;
use crate::kern::update::{QuellenName, Update};
use crate::linux::system::proc::{self, INSTALL_TIMEOUT, QUERY_TIMEOUT, SNAP};
use crate::linux::Pkg;
use anyhow::{bail, Result};

/// Snap-Namen: Kleinbuchstaben, Ziffern und `-`, 2–40 Zeichen, nicht mit `-` am Anfang.
pub fn is_snap_name(s: &str) -> bool {
    (2..=40).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Eine Zeile aus `snap refresh --list` oder `snap list` – beide beginnen mit `Name  Version  Rev`.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub version: String,
    pub rev: String,
}

/// Tabelle von `snap refresh --list` (`Name  Version  Rev  Size  Publisher  Notes`) oder
/// `snap list` (`Name  Version  Rev  Tracking  Publisher  Notes`) lesen.
pub fn parse_table(text: &str) -> Vec<Entry> {
    text.lines()
        .skip_while(|l| !l.starts_with("Name"))
        .skip(1)
        .filter_map(|l| {
            let mut cols = l.split_whitespace();
            let name = cols.next()?;
            let version = cols.next()?;
            let rev = cols.next().unwrap_or_default();
            is_snap_name(name).then(|| Entry {
                name: name.to_string(),
                version: version.to_string(),
                rev: rev.to_string(),
            })
        })
        .collect()
}

/// Neue Stände mit den installierten zusammenführen. Bleibt die Version gleich und ändert sich nur
/// die Revision (z. B. 0.9 → 0.9), wird die Revision dazugeschrieben – sonst sähe das Update so aus,
/// als ändere es nichts.
pub fn combine(updates: &[Entry], installed: &[Entry]) -> Vec<Pkg> {
    updates
        .iter()
        .map(|u| {
            let old = installed.iter().find(|i| i.name == u.name);
            let (mut from, mut to) = (old.map(|i| i.version.clone()).unwrap_or_default(), u.version.clone());
            if let Some(i) = old.filter(|i| i.version == u.version && i.rev != u.rev) {
                from = format!("{} (Rev {})", i.version, i.rev);
                to = format!("{} (Rev {})", u.version, u.rev);
            }
            Pkg {
                id: u.name.clone(),
                name: u.name.clone(),
                from,
                to,
            }
        })
        .collect()
}

pub fn available() -> bool {
    proc::available(SNAP)
}

/// Snaps mit neuer Version (ohne Rootrechte).
pub fn list() -> Result<Vec<Pkg>> {
    let out = proc::output(SNAP, &["refresh", "--list"], QUERY_TIMEOUT, "snap")?;
    let updates = parse_table(&String::from_utf8_lossy(&out.stdout));
    if updates.is_empty() {
        return Ok(Vec::new());
    }
    let installed = proc::output(SNAP, &["list"], QUERY_TIMEOUT, "snap")
        .map(|l| parse_table(&String::from_utf8_lossy(&l.stdout)))
        .unwrap_or_default();
    Ok(combine(&updates, &installed))
}

/// Snap als Quelle des gemeinsamen Ablaufs.
pub struct Snap;

impl Quelle for Snap {
    fn name(&self) -> QuellenName {
        QuellenName::Snap
    }

    fn suchen(&self) -> Result<Vec<Update>> {
        Ok(als_updates(QuellenName::Snap, list()?))
    }

    fn installieren(&self, ids: &[String]) -> Vec<(String, Ergebnis)> {
        erst_zusammen_dann_einzeln(ids, &refresh, &refresh)
    }
}

/// Genau diese Snaps aktualisieren (root).
pub fn refresh(names: &[String]) -> Result<()> {
    if let Some(bad) = names.iter().find(|n| !is_snap_name(n)) {
        bail!("Ungültiger Snap-Name: {bad}");
    }
    let mut args = vec!["refresh", "--"];
    args.extend(names.iter().map(String::as_str));
    let st = proc::status(SNAP, &args, INSTALL_TIMEOUT, "snap refresh")?;
    if !st.success() {
        bail!("snap refresh fehlgeschlagen ({st})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_refresh_list() {
        let text = "\
Name     Version        Rev    Size   Publisher   Notes
firefox  133.0.3-1      5437   281MB  mozilla✓    -
core22   20241119       1722   77MB   canonical✓  base
";
        let p = parse_table(text);
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].name.as_str(), p[0].version.as_str(), p[0].rev.as_str()),
            ("firefox", "133.0.3-1", "5437")
        );
        assert_eq!(p[1].name, "core22");
        assert!(parse_table("All snaps up to date.\n").is_empty());
    }

    #[test]
    fn parses_installed_versions() {
        let text = "\
Name     Version   Rev   Tracking         Publisher   Notes
firefox  132.0-1   5273  latest/stable/…  mozilla✓    -
";
        let p = parse_table(text);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].version.as_str(), p[0].rev.as_str()), ("132.0-1", "5273"));
    }

    fn e(name: &str, version: &str, rev: &str) -> Entry {
        Entry {
            name: name.into(),
            version: version.into(),
            rev: rev.into(),
        }
    }

    #[test]
    fn shows_revision_when_version_stays() {
        let updates = [
            e("snapd-desktop-integration", "0.9", "403"),
            e("firefox", "133.0", "5437"),
        ];
        let installed = [
            e("snapd-desktop-integration", "0.9", "391"),
            e("firefox", "132.0", "5273"),
        ];
        let p = combine(&updates, &installed);
        assert_eq!(
            (p[0].from.as_str(), p[0].to.as_str()),
            ("0.9 (Rev 391)", "0.9 (Rev 403)")
        );
        // Neue Version: wie bisher nur die Versionen.
        assert_eq!((p[1].from.as_str(), p[1].to.as_str()), ("132.0", "133.0"));
        // Nicht installiert gefunden: alte Version bleibt leer.
        let p = combine(&updates[..1], &[]);
        assert_eq!((p[0].from.as_str(), p[0].to.as_str()), ("", "0.9"));
    }

    #[test]
    fn checks_snap_names() {
        assert!(is_snap_name("firefox") && is_snap_name("core22") && is_snap_name("gnome-42-2204"));
        for bad in ["", "x", "-x", "Firefox", "a b", "--amend", "x;y"] {
            assert!(!is_snap_name(bad), "{bad}");
        }
    }
}
