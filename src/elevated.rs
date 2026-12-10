//! Admin-Teile einer Installation aus der Oberfläche.
//!
//! Die Oberfläche läuft ohne Adminrechte. Für Chocolatey- und Windows-Updates startet sie
//! diese EXE einmalig mit Adminrechten (eine UAC-Abfrage) und dem internen Befehl
//! `elevated-install`. Das Ergebnis kommt als JSON-Datei zurück.
//!
//! Sicherheit: Es werden nur Chocolatey-Pakete aktualisiert, die laut einer frischen
//! Abfrage tatsächlich veraltet sind – der Befehl taugt nicht dazu, beliebige Pakete
//! mit Adminrechten zu installieren.

use crate::winupdate::{self, InstallSummary};
use crate::{choco, ps};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ItemResult {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub items: Vec<ItemResult>,
    pub windows: Option<InstallSummary>,
    pub windows_error: Option<String>,
}

/// Paket-Angabe `id` oder `id=version` zerlegen.
pub fn split_spec(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once('=') {
        Some((id, v)) if !v.is_empty() => (id, Some(v)),
        _ => (spec.trim_end_matches('='), None),
    }
}

/// Argumente für `elevated-install` bauen.
pub fn args(choco: &[String], windows: bool, result: &Path) -> Vec<String> {
    let mut a = vec!["elevated-install".to_string()];
    for spec in choco {
        a.push("--choco".into());
        a.push(spec.clone());
    }
    if windows {
        a.push("--windows".into());
    }
    a.push("--result".into());
    a.push(result.display().to_string());
    a
}

/// Wird mit Adminrechten ausgeführt und schreibt das Ergebnis nach `result`.
pub fn run(choco_specs: &[String], windows: bool, result: &Path) -> Result<()> {
    if !ps::is_admin() {
        bail!("elevated-install braucht Administratorrechte");
    }
    let mut report = Report::default();

    if !choco_specs.is_empty() {
        let exe = choco::exe();
        let outdated: Vec<String> = match &exe {
            Some(e) => choco::list_upgrades(e)
                .unwrap_or_default()
                .into_iter()
                .map(|u| u.id)
                .collect(),
            None => Vec::new(),
        };
        for spec in choco_specs {
            let (id, version) = split_spec(spec);
            let item = match &exe {
                None => ItemResult { id: id.into(), ok: false, error: Some("Chocolatey nicht gefunden".into()) },
                Some(_) if !outdated.iter().any(|o| o.eq_ignore_ascii_case(id)) => ItemResult {
                    id: id.into(),
                    ok: false,
                    error: Some("Paket ist nicht (mehr) in der Liste veralteter Chocolatey-Pakete".into()),
                },
                Some(e) => {
                    let r = match version {
                        Some(v) => choco::install_version(e, id, v, true),
                        None => choco::upgrade(e, id, true),
                    };
                    match r {
                        Ok(true) => ItemResult { id: id.into(), ok: true, error: None },
                        Ok(false) => ItemResult {
                            id: id.into(),
                            ok: false,
                            error: Some("Der Installer hat einen Fehler gemeldet.".into()),
                        },
                        Err(err) => ItemResult { id: id.into(), ok: false, error: Some(format!("{err:#}")) },
                    }
                }
            };
            report.items.push(item);
        }
    }

    if windows {
        match winupdate::install_all() {
            Ok(s) => report.windows = Some(s),
            Err(e) => report.windows_error = Some(format!("{e:#}")),
        }
    }

    std::fs::write(result, serde_json::to_string(&report)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_specs() {
        assert_eq!(split_spec("python"), ("python", None));
        assert_eq!(split_spec("python=3.15.0"), ("python", Some("3.15.0")));
        assert_eq!(split_spec("python="), ("python", None));
    }

    #[test]
    fn builds_args() {
        let a = args(&["vlc".into(), "python=3.15.0".into()], true, Path::new(r"C:\Temp\r.json"));
        assert_eq!(
            a,
            vec!["elevated-install", "--choco", "vlc", "--choco", "python=3.15.0", "--windows", "--result", r"C:\Temp\r.json"]
        );
    }
}
