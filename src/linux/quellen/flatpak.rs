//! Flatpak-Apps (Linux Mint, Pop!_OS; unter Ubuntu nachinstallierbar).
//!
//! Flatpak kennt Apps für alle Benutzer (`--system`, braucht Rootrechte) und nur für den eigenen
//! Benutzer (`--user`, ohne Rootrechte). Beides wird getrennt gesucht und aktualisiert.

use super::als_updates;
use crate::kern::ablauf::{erst_zusammen_dann_einzeln, Ergebnis};
use crate::kern::quelle::Quelle;
use crate::kern::update::{QuellenName, Update};
use crate::linux::system::proc::{self, FLATPAK, INSTALL_TIMEOUT, QUERY_TIMEOUT};
use crate::linux::Pkg;
use anyhow::{bail, Result};

/// Flatpak-ID wie `org.mozilla.firefox`: mindestens drei Teile aus Buchstaben, Ziffern, `_` und `-`.
pub fn is_app_id(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    s.len() <= 255
        && parts.len() >= 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && !p.starts_with(|c: char| c.is_ascii_digit() || c == '-')
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

/// Ausgabe von `flatpak remote-ls --updates --columns=application,version` (tab-getrennt).
pub fn parse_updates(text: &str) -> Vec<Pkg> {
    text.lines()
        .filter_map(|l| {
            let mut cols = l.split('\t');
            let id = cols.next()?.trim();
            let to = cols.next().unwrap_or("").trim();
            is_app_id(id).then(|| Pkg {
                id: id.to_string(),
                name: id.rsplit('.').next().unwrap_or(id).to_string(),
                from: String::new(),
                to: if to.is_empty() { "neu".into() } else { to.to_string() },
            })
        })
        .collect()
}

pub fn available() -> bool {
    proc::available(FLATPAK)
}

/// Updates für `--system` oder `--user`.
pub fn list(scope: &str) -> Result<Vec<Pkg>> {
    let out = proc::output(
        FLATPAK,
        &["remote-ls", scope, "--updates", "--columns=application,version"],
        QUERY_TIMEOUT,
        "flatpak",
    )?;
    if !out.status.success() {
        bail!("flatpak: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(parse_updates(&String::from_utf8_lossy(&out.stdout)))
}

/// Flatpak als Quelle des gemeinsamen Ablaufs: für alle Benutzer (`--system`) oder nur den eigenen.
pub struct Flatpak {
    benutzer: bool,
}

impl Flatpak {
    pub fn system() -> Self {
        Self { benutzer: false }
    }

    pub fn benutzer() -> Self {
        Self { benutzer: true }
    }

    fn bereich(&self) -> &'static str {
        if self.benutzer {
            "--user"
        } else {
            "--system"
        }
    }
}

impl Quelle for Flatpak {
    fn name(&self) -> QuellenName {
        if self.benutzer {
            QuellenName::FlatpakBenutzer
        } else {
            QuellenName::Flatpak
        }
    }

    fn suchen(&self) -> Result<Vec<Update>> {
        Ok(als_updates(self.name(), list(self.bereich())?))
    }

    fn installieren(&self, ids: &[String]) -> Vec<(String, Ergebnis)> {
        let up = |n: &[String]| update(self.bereich(), n);
        erst_zusammen_dann_einzeln(ids, &up, &up)
    }
}

/// Genau diese Apps aktualisieren (`--system` nur als root).
pub fn update(scope: &str, ids: &[String]) -> Result<()> {
    if let Some(bad) = ids.iter().find(|n| !is_app_id(n)) {
        bail!("Ungültige Flatpak-ID: {bad}");
    }
    if !matches!(scope, "--system" | "--user") {
        bail!("Ungültiger Bereich: {scope}");
    }
    let mut args = vec!["update", scope, "-y", "--noninteractive", "--"];
    args.extend(ids.iter().map(String::as_str));
    let st = proc::status(FLATPAK, &args, INSTALL_TIMEOUT, "flatpak update")?;
    if !st.success() {
        bail!("flatpak update fehlgeschlagen ({st})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_updates() {
        let text = "org.mozilla.firefox\t133.0.3\norg.gnome.Platform\t\nkaputt\t1\n";
        let p = parse_updates(text);
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].id.as_str(), p[0].to.as_str(), p[0].name.as_str()),
            ("org.mozilla.firefox", "133.0.3", "firefox")
        );
        assert_eq!(p[1].to, "neu");
    }

    #[test]
    fn checks_app_ids() {
        assert!(is_app_id("org.mozilla.firefox") && is_app_id("com.github.tchx84.Flatseal"));
        for bad in [
            "",
            "firefox",
            "org.mozilla",
            "org..x",
            "org.mozilla.fire fox",
            "--user.a.b",
            "org.x.;rm",
        ] {
            assert!(!is_app_id(bad), "{bad}");
        }
    }
}
