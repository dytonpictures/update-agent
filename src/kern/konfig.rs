//! Versionierte JSON-Dateien. Der Aufrufer bestimmt den geschützten Systempfad.
use super::kanal::Kanal;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Schema;

impl TryFrom<u32> for Schema {
    type Error = &'static str;
    fn try_from(n: u32) -> Result<Self, Self::Error> {
        if n == 1 {
            Ok(Self)
        } else {
            Err("Unbekannte Konfigurationsversion")
        }
    }
}

impl From<Schema> for u32 {
    fn from(_: Schema) -> Self {
        1
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct System {
    schema_version: Schema,
    channel: Kanal,
}

/// Kein Überschreiben über Links oder alte temporäre Dateien. Die Veröffentlichung
/// erfolgt erst nach dem vollständigen Schreiben auf demselben Laufwerk.
pub fn speichern(path: &Path, wert: &impl Serialize) -> Result<()> {
    static NUMMER: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().context("Ordner fehlt")?;
    #[cfg(windows)]
    if crate::win::system::sys::link_on_path(path).is_some() {
        bail!("Verknüpfung im Pfad von {}", path.display());
    }
    fs::create_dir_all(parent)?;
    let tmp = path.with_added_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NUMMER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, wert)?;
        file.write_all(b"\n")?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o644))?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.with_context(|| format!("{} konnte nicht gespeichert werden", path.display()))
}

fn system(dir: &Path) -> Result<Option<System>> {
    let path = dir.join("system.json");
    match fs::read(&path) {
        Ok(bytes) => {
            Ok(Some(serde_json::from_slice(&bytes).with_context(|| {
                format!("Ungültige Systemkonfiguration: {}", path.display())
            })?))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn kanal(dir: &Path) -> Kanal {
    match system(dir) {
        Ok(Some(cfg)) => cfg.channel,
        Ok(None) => Kanal::aus_datei(fs::read_to_string(dir.join("kanal.txt")).ok().as_deref()),
        Err(_) => Kanal::Stabil,
    }
}

/// Nur nach der Rechteprüfung der jeweiligen Plattform aufrufen.
pub fn kanal_speichern(dir: &Path, channel: Kanal) -> Result<()> {
    system(dir)?; // Keine beschädigte oder neuere Konfiguration überschreiben.
    speichern(
        &dir.join("system.json"),
        &System {
            schema_version: Schema,
            channel,
        },
    )?;
    match fs::remove_file(dir.join("kanal.txt")) {
        Err(e) if e.kind() != ErrorKind::NotFound => bail!("Alte Kanaldatei konnte nicht entfernt werden: {e}"),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kanal_migriert_und_bleibt_bei_fehlern_stabil() {
        let dir = std::env::temp_dir().join(format!("ua-system-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let alt = dir.join("kanal.txt");
        let neu = dir.join("system.json");
        fs::write(&alt, "Beta\r\n").unwrap();
        assert_eq!(kanal(&dir), Kanal::Beta);
        for &k in Kanal::alle() {
            kanal_speichern(&dir, k).unwrap();
            assert_eq!(kanal(&dir), k);
            assert!(!alt.exists());
            let json: serde_json::Value = serde_json::from_slice(&fs::read(&neu).unwrap()).unwrap();
            assert_eq!(json["channel"], k.name());
            assert_eq!(json["schema_version"], 1);
        }
        fs::write(&alt, "beta").unwrap();
        for bad in [
            "{",
            r#"{"schema_version":2,"channel":"beta"}"#,
            r#"{"schema_version":1,"channel":"nightly"}"#,
        ] {
            fs::write(&neu, bad).unwrap();
            assert_eq!(kanal(&dir), Kanal::Stabil);
            assert!(kanal_speichern(&dir, Kanal::Beta).is_err());
            assert_eq!(fs::read_to_string(&neu).unwrap(), bad);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
