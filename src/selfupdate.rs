//! Selbst-Update nach dem OTA-Prinzip (siehe `ota.rs`): signiertes Manifest aus dem öffentlichen Release.
//!
//! Ablauf: Manifest prüfen → passende EXE in einen frischen Temp-Ordner laden → Größe und SHA256 gegen das
//! signierte Manifest prüfen → die INSTALLIERTE, geschützte Kopie installiert sie per UAC
//! (`install-verified`), nachdem sie den Hash im Programmordner erneut geprüft hat.
//! Der geplante Task installiert ohne Rückfrage (`main.rs`, `self_update_unattended`).

use crate::apps::compare_versions;
use crate::installer::{self, Options};
use crate::ota;
use crate::sys;
use anyhow::{bail, Context, Result};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub manifest: ota::Manifest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    Available(Release),
    /// Dieser Build hat keinen öffentlichen Schlüssel – Agent-Updates sind aus.
    NotConfigured,
    Failed(String),
}

/// Ist `candidate` neuer als `current`? Ein Zusatz (`0.4.0-beta`) ist eine Vorabversion und
/// damit ÄLTER als dieselbe Nummer ohne Zusatz (wie bei SemVer).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let split = |v: &str| -> (String, Option<String>) {
        match v.split_once('-') {
            Some((n, s)) => (n.to_string(), Some(s.to_string())),
            None => (v.to_string(), None),
        }
    };
    let ((cn, cs), (un, us)) = (split(candidate), split(current));
    match compare_versions(&cn, &un) {
        Ordering::Equal => match (cs, us) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => compare_versions(&a, &b) == Ordering::Greater,
            _ => false,
        },
        ord => ord == Ordering::Greater,
    }
}

/// Neuer als `current`? Sonst „aktuell“ (auch wenn `latest` älter ist, z. B. ein zurückgezogenes Release).
pub fn classify(m: ota::Manifest, current: &str) -> Check {
    if is_newer(&m.version, current) {
        Check::Available(Release {
            version: m.version.clone(),
            manifest: m,
        })
    } else {
        Check::UpToDate
    }
}

/// Update-Kanal des Agenten: nur freigegebene Versionen oder auch Vorabversionen (Beta, #18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Beta,
}

/// Datei im geschützten Programmordner – nur mit Adminrechten änderbar. Eine Einstellung aus dem
/// Benutzerprofil dürfte nur einschränken; „Beta an“ gibt aber mehr frei.
const CHANNEL_FILE: &str = "kanal.txt";

fn channel_from(text: Option<&str>) -> Channel {
    match text.map(str::trim) {
        Some(t) if t.eq_ignore_ascii_case("beta") => Channel::Beta,
        _ => Channel::Stable,
    }
}

pub fn channel() -> Channel {
    channel_from(
        std::fs::read_to_string(sys::install_dir().join(CHANNEL_FILE))
            .ok()
            .as_deref(),
    )
}

/// Kanal speichern (nur mit Adminrechten, nur für die installierte Version).
pub fn set_channel(c: Channel) -> Result<()> {
    if !sys::is_admin() {
        bail!("Der Update-Kanal lässt sich nur mit Administratorrechten ändern");
    }
    let dir = sys::install_dir();
    if !dir.is_dir() {
        bail!("Der Update-Agent ist nicht installiert");
    }
    let path = dir.join(CHANNEL_FILE);
    match c {
        Channel::Beta => std::fs::write(&path, "beta\n").context("Kanal nicht gespeichert")?,
        Channel::Stable => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).context("Kanal nicht gespeichert"),
            _ => {}
        },
    }
    Ok(())
}

/// Gibt es eine neuere Agent-Version (im eingestellten Kanal)?
pub fn check() -> Check {
    if ota::public_key().is_none() {
        return Check::NotConfigured;
    }
    match ota::latest_for(channel() == Channel::Beta) {
        Ok(m) => classify(m, installer::VERSION),
        Err(e) => Check::Failed(format!("{e:#}")),
    }
}

/// „Was ist neu?“ aus dem signierten Manifest der Version.
pub fn release_notes(version: &str) -> Option<String> {
    let notes = ota::for_version(version).ok()?.notes;
    (!notes.trim().is_empty()).then_some(notes)
}

/// Eine heruntergeladene, geprüfte neue Version.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub exe: PathBuf,
}

/// Lädt die passende EXE in einen frischen Temp-Ordner und prüft sie gegen das signierte Manifest.
pub fn download(r: &Release) -> Result<Downloaded> {
    // Nicht vorhersagbarer Name und exklusiv angelegt (schlägt fehl, wenn es ihn schon gibt).
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("update-agent-selfupdate-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).context("Download-Ordner konnte nicht angelegt werden")?;
    let exe = dir.join("update-agent.exe");
    match ota::download_exe(&r.manifest, &exe) {
        Ok(_) => Ok(Downloaded { exe }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// Argumente für `install-verified` (ausgeführt von der installierten, geschützten Kopie).
/// Bewusst ohne Prüfsumme: Was installiert werden darf, entscheidet allein das signierte Manifest,
/// das der Admin-Teil selbst lädt – nie eine Angabe des Aufrufers ohne Adminrechte.
pub fn verified_args(from: &Path, opts: &Options) -> Vec<String> {
    let mut a = vec![
        "install-verified".to_string(),
        "--from".into(),
        from.display().to_string(),
    ];
    // Dieselben Optionen wie install-self (ohne den Befehlsnamen).
    a.extend(opts.to_args().into_iter().skip(1));
    a
}

/// Welche Datei darf der Admin-Teil installieren? Nur eine NEUERE Version als die installierte und
/// nur die Datei für diesen PC – Größe und SHA256 kommen aus dem signierten Manifest.
pub fn expected_entry(m: &ota::Manifest, current: &str, native: &str) -> Result<ota::FileEntry> {
    if !is_newer(&m.version, current) {
        bail!(
            "Version {} ist nicht neuer als die installierte Version {current} – Update verworfen.",
            m.version
        );
    }
    ota::pick_file(m, native)
        .cloned()
        .context("Für diesen PC gibt es keine passende Datei")
}

/// Läuft mit Adminrechten in der INSTALLIERTEN Kopie: lädt und prüft das signierte Manifest selbst
/// (eingestellter Kanal), kopiert die neue EXE in den geschützten Programmordner und prüft dort Größe
/// und SHA256 gegen das Manifest. Eine fremde Datei oder eine ältere Version wird so nie installiert,
/// auch nicht, wenn ein Programm ohne Adminrechte die UAC-Abfrage mit eigenen Angaben auslöst.
pub fn install_verified(from: &Path, opts: &Options) -> Result<()> {
    if !sys::running_installed() {
        bail!("install-verified nur aus der installierten Version");
    }
    if ota::public_key().is_none() {
        bail!(ota::NOT_CONFIGURED);
    }
    let manifest = ota::latest_for(channel() == Channel::Beta).context("Signiertes Manifest nicht verfügbar")?;
    let entry = expected_entry(&manifest, installer::VERSION, ota::native_arch())?;
    let staged = sys::install_dir().join("update-agent.new.exe");
    let _ = std::fs::remove_file(&staged);
    std::fs::copy(from, &staged).context("Neue Version konnte nicht bereitgestellt werden")?;
    let result = (|| -> Result<()> {
        ota::check_file(&staged, &entry)?;
        installer::install_from(&staged, opts).map(|_| ())
    })();
    let _ = std::fs::remove_file(&staged);
    result
}

/// Installiert die geladene Version (UAC-Abfrage) mit den aktuellen Optionen und räumt danach auf.
/// Mit Adminrechten läuft die INSTALLIERTE Kopie (`install-verified`), nie die Datei aus dem Temp-Ordner.
pub fn install(d: &Downloaded) -> Result<()> {
    // Den aufrufenden Prozess (Fenster/CLI) nicht beenden – er startet danach die neue Version.
    // Benutzerbezogenes (Autostart) nicht im Admin-Teil – der könnte zu einem anderen Konto gehören.
    let opts = Options {
        keep_pid: Some(std::process::id()),
        skip_user: true,
        ..Options::current()
    };
    let result = installer::run_elevated_exe(&sys::installed_exe(), &verified_args(&d.exe, &opts));
    if let Some(dir) = d.exe.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    match result? {
        0 => opts
            .apply_user_parts()
            .context("Autostart konnte nicht eingerichtet werden"),
        code => bail!("Installation der neuen Version fehlgeschlagen (Code {code}) – Details im Log."),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn channel_is_stable_unless_file_says_beta() {
        assert_eq!(channel_from(None), Channel::Stable);
        assert_eq!(channel_from(Some("Beta\r\n")), Channel::Beta);
        assert_eq!(channel_from(Some("nightly")), Channel::Stable);
    }

    use super::*;

    #[test]
    fn compares_versions_for_update() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("0.10.0", "0.9.1"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
    }

    #[test]
    fn installed_copy_verifies_before_installing() {
        let opts = Options {
            autostart: true,
            start_menu: false,
            desktop: true,
            schedule: None,
            keep_pid: Some(42),
            skip_user: true,
            stop_running: true,
        };
        assert_eq!(
            verified_args(Path::new(r"C:\Temp\x y\update-agent.exe"), &opts),
            vec![
                "install-verified".to_string(),
                "--from".into(),
                r"C:\Temp\x y\update-agent.exe".into(),
                "--autostart".into(),
                "--no-start-menu".into(),
                "--keep-pid".into(),
                "42".into(),
                "--skip-user".into(),
            ]
        );
    }

    #[test]
    fn older_manifest_is_not_update() {
        let m = |v: &str| ota::Manifest {
            product: ota::PRODUCT.into(),
            version: v.into(),
            notes: String::new(),
            files: Vec::new(),
        };
        assert_eq!(classify(m("0.4.1"), "0.5.0"), Check::UpToDate);
        assert_eq!(classify(m("0.5.0"), "0.5.0"), Check::UpToDate);
        assert!(matches!(classify(m("0.5.1"), "0.5.0"), Check::Available(r) if r.version == "0.5.1"));
    }

    #[test]
    fn admin_part_only_installs_newer_signed_file_for_this_pc() {
        let entry = |arch: &str| ota::FileEntry {
            arch: arch.into(),
            file: format!("update-agent-{arch}.exe"),
            sha256: "a".repeat(64),
            size: 7,
        };
        let m = |v: &str| ota::Manifest {
            product: ota::PRODUCT.into(),
            version: v.into(),
            notes: String::new(),
            files: vec![entry("x64")],
        };
        // Angriff: gleiche oder ältere (verwundbare) Version unterschieben.
        assert!(expected_entry(&m("0.4.6"), "0.4.6", "x64").is_err());
        assert!(expected_entry(&m("0.4.0"), "0.4.6", "x64").is_err());
        // Neuere Version: Größe und Prüfsumme kommen aus dem Manifest.
        assert_eq!(expected_entry(&m("0.4.7"), "0.4.6", "x64").unwrap(), entry("x64"));
        // ARM64 nimmt notfalls x64; eine unbekannte Architektur bekommt nichts.
        assert_eq!(expected_entry(&m("0.4.7"), "0.4.6", "arm64").unwrap(), entry("x64"));
        assert!(expected_entry(&m("0.4.7"), "0.4.6", "x86").is_err());
    }

    #[test]
    fn prerelease_suffix_is_not_newer_than_final() {
        assert!(!is_newer("0.4.0-beta", "0.4.0")); // Vorabversion derselben Nummer: kein Update
        assert!(is_newer("0.4.0", "0.4.0-beta")); // fertige Version ersetzt die Vorabversion
        assert!(is_newer("0.5.0-beta", "0.4.0")); // höhere Nummer bleibt neuer
        assert!(!is_newer("0.4.0-beta.2", "0.4.0-beta.2"));
    }
}
