//! Admin-Teile einer Installation aus der Oberfläche.
//!
//! Die Oberfläche läuft ohne Adminrechte. Für Chocolatey- und Windows-Updates startet sie
//! diese EXE einmalig mit Adminrechten (eine UAC-Abfrage) und dem internen Befehl
//! `elevated-install`. Das Ergebnis kommt als JSON-Datei zurück.
//!
//! Sicherheit: Es werden nur Chocolatey-Pakete aktualisiert, die laut einer frischen
//! Abfrage tatsächlich veraltet sind – der Befehl taugt nicht dazu, beliebige Pakete
//! mit Adminrechten zu installieren. Ebenso Windows Update: optionale Updates nur mit geprüfter
//! UpdateID, die eine frische Suche findet.

use crate::apps::Installed;
use crate::winupdate::{self, InstallSummary, WinChoice};
use crate::{choco, ps};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ItemResult {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
    /// Installiert, aber erst nach einem Neustart wirksam. Fehlt in Reports älterer Versionen.
    #[serde(default)]
    pub reboot: bool,
}

impl ItemResult {
    fn new(id: &str, result: Result<Installed>) -> Self {
        match result {
            Ok(done) => Self {
                id: id.into(),
                ok: true,
                error: None,
                reboot: done == Installed::RebootRequired,
            },
            Err(e) => Self {
                id: id.into(),
                ok: false,
                error: Some(format!("{e:#}")),
                reboot: false,
            },
        }
    }

    /// Ergebnis für die Oberfläche: Erfolg (ggf. mit Neustart) oder Fehlergrund.
    pub fn outcome(&self) -> std::result::Result<Installed, String> {
        match (self.ok, self.reboot) {
            (true, true) => Ok(Installed::RebootRequired),
            (true, false) => Ok(Installed::Done),
            (false, _) => Err(self.error.clone().unwrap_or_else(|| "Unbekannter Fehler".into())),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub items: Vec<ItemResult>,
    pub windows: Option<InstallSummary>,
    pub windows_error: Option<String>,
    /// Meldung zum Wiederherstellungspunkt (fehlt in Reports älterer Versionen).
    #[serde(default)]
    pub restore: Option<String>,
}

/// Paket-Angabe `id` oder `id=version` zerlegen.
pub fn split_spec(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once('=') {
        Some((id, v)) if !v.is_empty() => (id, Some(v)),
        _ => (spec.trim_end_matches('='), None),
    }
}

/// Argumente für `elevated-install` bauen.
pub fn args(choco: &[String], windows: &WinChoice, result: &Path) -> Vec<String> {
    let mut a = vec!["elevated-install".to_string()];
    for spec in choco {
        a.push("--choco".into());
        a.push(spec.clone());
    }
    if windows.regular {
        a.push("--windows".into());
    }
    for id in &windows.optional_ids {
        a.push("--windows-optional".into());
        a.push(id.clone());
    }
    a.push("--result".into());
    a.push(result.display().to_string());
    a
}

/// Wird mit Adminrechten ausgeführt und schreibt das Ergebnis nach `result`.
pub fn run(choco_specs: &[String], windows: &WinChoice, result: &Path) -> Result<()> {
    if !ps::is_admin() {
        bail!("elevated-install braucht Administratorrechte");
    }
    if let Some(bad) = windows.optional_ids.iter().find(|id| !winupdate::is_update_id(id)) {
        bail!("Ungültige Update-ID: {bad}");
    }
    let mut report = Report::default();
    if !choco_specs.is_empty() || !windows.is_empty() {
        // Protokolliert wird in der Oberfläche (sie liest den Report), sonst stünde es doppelt im Log.
        report.restore = crate::restore::before_updates(&crate::store::Config::load().unwrap_or_default());
    }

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
            let result = match &exe {
                None => Err(anyhow!("Chocolatey nicht gefunden")),
                Some(_) if !outdated.iter().any(|o| o.eq_ignore_ascii_case(id)) => Err(anyhow!(
                    "Paket ist nicht (mehr) in der Liste veralteter Chocolatey-Pakete"
                )),
                Some(e) => match version {
                    Some(v) => choco::install_version(e, id, v, true),
                    None => choco::upgrade(e, id, true),
                },
            };
            let item = ItemResult::new(id, result);
            report.items.push(item);
        }
    }

    if !windows.is_empty() {
        match winupdate::install(windows) {
            Ok(s) => report.windows = Some(s),
            Err(e) => report.windows_error = Some(format!("{e:#}")),
        }
    }

    write_report(result, &report)
}

/// Schreibt den Report für die Oberfläche – NUR in eine neu angelegte Datei.
/// Der Pfad liegt im Temp-Ordner des Benutzers; stünde dort schon etwas (z. B. ein Symlink auf
/// eine Systemdatei), würden wir sonst mit Adminrechten eine fremde Datei überschreiben.
pub fn write_report(path: &Path, report: &Report) -> Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("Ergebnisdatei {} konnte nicht neu angelegt werden", path.display()))?;
    f.write_all(serde_json::to_string(report)?.as_bytes())?;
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
        let a = args(
            &["vlc".into(), "python=3.15.0".into()],
            &WinChoice {
                regular: true,
                optional_ids: vec!["8a6a4f4e-1c2b-4d5e-9f00-0123456789ab".into()],
            },
            Path::new(r"C:\Temp\r.json"),
        );
        assert_eq!(
            a,
            vec![
                "elevated-install",
                "--choco",
                "vlc",
                "--choco",
                "python=3.15.0",
                "--windows",
                "--windows-optional",
                "8a6a4f4e-1c2b-4d5e-9f00-0123456789ab",
                "--result",
                r"C:\Temp\r.json"
            ]
        );
    }

    #[test]
    fn reads_report_without_reboot_field() {
        let r: Report = serde_json::from_str(
            r#"{"items":[{"id":"vlc","ok":true,"error":null}],"windows":null,"windows_error":null}"#,
        )
        .unwrap();
        assert!(r.items[0].ok && !r.items[0].reboot);
        assert!(r.restore.is_none());
    }

    #[test]
    fn never_writes_into_an_existing_path() {
        // Steht dort schon etwas (z. B. ein untergeschobener Symlink auf eine Systemdatei),
        // darf der Admin-Teil NICHT hineinschreiben.
        let p = std::env::temp_dir().join(format!("update-agent-test-report-{}.json", std::process::id()));
        std::fs::write(&p, "fremd").unwrap();
        assert!(write_report(&p, &Report::default()).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "fremd");
        std::fs::remove_file(&p).unwrap();
        // Neuer Pfad: wird angelegt.
        assert!(write_report(&p, &Report::default()).is_ok());
        std::fs::remove_file(&p).unwrap();
    }
}
