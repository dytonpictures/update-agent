//! Selbst-Update nach dem OTA-Prinzip (siehe `ota.rs`): signiertes Manifest aus dem öffentlichen Release.
//!
//! Ablauf: Manifest prüfen → passende EXE in einen frischen Temp-Ordner laden → Größe und SHA256 gegen das
//! signierte Manifest prüfen → die INSTALLIERTE, geschützte Kopie installiert sie per UAC
//! (`install-verified`), nachdem sie den Hash im Programmordner erneut geprüft hat.
//! Der geplante Task installiert ohne Rückfrage (`main.rs`, `self_update_unattended`).

use crate::kern::{
    konfig, ota,
    rollback::{self, Entscheidung, Sicherung},
};
use crate::win::agent::installer::{self, Options};
use crate::win::daten::store;
use crate::win::system::sys;
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Read;
use std::os::windows::{fs::OpenOptionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::Command;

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

pub use crate::kern::version::is_newer;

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

pub use crate::kern::kanal::Kanal;

pub fn channel() -> Kanal {
    crate::kern::konfig::kanal(&sys::install_dir())
}

/// Kanal speichern (nur mit Adminrechten, nur für die installierte Version).
pub fn set_channel(c: Kanal) -> Result<()> {
    if !sys::is_admin() {
        bail!("Der Update-Kanal lässt sich nur mit Administratorrechten ändern");
    }
    let dir = sys::install_dir();
    if !dir.is_dir() {
        bail!("Der Update-Agent ist nicht installiert");
    }
    crate::kern::konfig::kanal_speichern(&dir, c)
}

/// Gibt es eine neuere Agent-Version (im eingestellten Kanal)?
pub fn check() -> Check {
    if ota::public_key().is_none() {
        return Check::NotConfigured;
    }
    match freigabe() {
        Ok(Some(m)) => classify(m, installer::VERSION),
        Ok(None) => Check::UpToDate,
        Err(e) => Check::Failed(format!("{e:#}")),
    }
}

/// „Was ist neu?“ aus dem signierten Manifest der Version.
pub fn release_notes(version: &str) -> Option<String> {
    let notes = ota::for_version(version)
        .or_else(|e| {
            if channel() == Kanal::EarlyAccess {
                ota::for_version(&format!("{version}-early"))
            } else {
                Err(e)
            }
        })
        .ok()?
        .notes;
    (!notes.trim().is_empty()).then_some(notes)
}

/// Eine heruntergeladene, geprüfte neue Version.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub exe: PathBuf,
}

/// Lädt die passende EXE in einen frischen Temp-Ordner und prüft sie gegen das signierte Manifest.
pub fn download(r: &Release) -> Result<Downloaded> {
    download_mit_fortschritt(r, |_| {})
}

pub fn download_mit_fortschritt(r: &Release, melden: impl FnMut(ota::Fortschritt)) -> Result<Downloaded> {
    let eintrag = expected_entry(&r.manifest, installer::VERSION, ota::native_arch())?;
    // Nicht vorhersagbarer Name und exklusiv angelegt (schlägt fehl, wenn es ihn schon gibt).
    let nonce = ota::sha256_hex(&ota::new_seed()?);
    let basis = if sys::is_admin() {
        let pfad = sys::install_dir();
        if sys::link_on_path(&pfad).is_some() {
            bail!("Verknüpfung im Programmordner – abgebrochen.");
        }
        pfad
    } else {
        std::env::temp_dir()
    };
    let dir = basis.join(format!("update-agent-selfupdate-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).context("Download-Ordner konnte nicht angelegt werden")?;
    let exe = dir.join("update-agent.exe");
    match ota::paket_laden(&r.manifest, &eintrag, &exe, melden) {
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

const VORHER: &str = "update-agent.previous.exe";
const SICHERUNG: &str = "update-agent.previous.json";

fn freigabe() -> Result<Option<ota::Manifest>> {
    let m = ota::latest_for(channel()).context("Signiertes Manifest nicht verfügbar")?;
    if !is_newer(&m.version, installer::VERSION)
        || !m.freigegeben()
        || rollback::ist_gesperrt(&m.version, &rollback::sperren(&sys::install_dir())?)
    {
        return Ok(None);
    }
    Ok(Some(m))
}

/// Die WorkLock hält beim UAC-Aufruf bereits der aufrufende Prozess. Die
/// zusätzliche Dateisperre schützt den gemeinsamen Zielpfad auch dann, wenn
/// jemand install-verified direkt oder mehrfach gleichzeitig aufruft.
fn sichern() -> Result<fs::File> {
    if !sys::is_admin() || !sys::running_installed() || !sys::exe_is_protected(&sys::installed_exe()) {
        bail!("Nur mit Administratorrechten aus der installierten Version möglich.");
    }
    let dir = sys::install_dir();
    for datei in [
        VORHER,
        SICHERUNG,
        "update-agent.new.exe",
        "update-agent.old.exe",
        "update-agent.ota.lock",
        rollback::SPERRLISTE,
    ] {
        if sys::link_on_path(&dir.join(datei)).is_some() {
            bail!("Verknüpfung im Programmordner – abgebrochen.");
        }
    }
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(dir.join("update-agent.ota.lock"))
        .context("Programmordner ist belegt oder nicht beschreibbar")
}

fn start_ok(version: &str) -> bool {
    let mut cmd = Command::new(sys::installed_exe());
    cmd.arg("--version")
        .current_dir(sys::install_dir())
        .creation_flags(crate::win::system::ps::CREATE_NO_WINDOW);
    sys::output(&mut cmd, sys::MINUTE, "Startprüfung").is_ok_and(|out| {
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == format!("update-agent {version}")
    })
}

fn zurueck(s: &Sicherung, laufend: &str) -> Result<String> {
    let dir = sys::install_dir();
    let ziel = sys::installed_exe();
    let vorher = dir.join(VORHER);
    s.pruefen(laufend, &ota::file_sha256(&ziel)?, &ota::file_sha256(&vorher)?)?;
    let sperre = rollback::sperren_hinzufuegen(&dir, laufend);
    let alt = dir.join("update-agent.old.exe");
    rollback::tauschen(&ziel, &vorher, &alt)?;
    let _ = fs::remove_file(alt);
    let _ = fs::remove_file(dir.join(SICHERUNG));
    store::log(&format!("Update-Agent {laufend} zurückgesetzt auf {}", s.vorher));
    installer::version_eintragen(&s.vorher)?;
    sperre.context("Vorige Version wiederhergestellt, Sperrliste konnte nicht gespeichert werden")?;
    Ok(s.vorher.clone())
}

/// Manueller Rückweg ohne Netz, nur auf die unveränderte vorherige Installation.
pub fn rollback() -> Result<String> {
    let _sperre = sichern()?;
    let bytes = fs::read(sys::install_dir().join(SICHERUNG)).context("Keine Sicherung gefunden")?;
    let s: Sicherung = serde_json::from_slice(&bytes)?;
    zurueck(&s, installer::VERSION)
}

/// Einziger Pfad für Aufgabe und UAC. Das Manifest kommt immer frisch aus
/// dem geschützten Kanal. Einstellungen, Verknüpfungen und Aufgaben bleiben bestehen.
fn aktualisieren(von: Option<&Path>) -> Result<Option<String>> {
    let _sperre = sichern()?;
    let Some(m) = freigabe()? else { return Ok(None) };
    let eintrag = expected_entry(&m, installer::VERSION, ota::native_arch())?;
    let dir = sys::install_dir();
    let neu = dir.join("update-agent.new.exe");
    let _ = fs::remove_file(&neu);
    let bereit = if let Some(pfad) = von {
        // Nur den Inhalt übernehmen, keine Berechtigungen oder weiteren Datenströme.
        (|| -> Result<()> {
            let quelle = fs::File::open(pfad)?;
            let meta = quelle.metadata()?;
            if !meta.is_file() || meta.len() != eintrag.size {
                bail!("Die geladene Programmdatei passt nicht zur neuen Version.");
            }
            let mut datei = fs::File::create_new(&neu)?;
            std::io::copy(&mut quelle.take(eintrag.size), &mut datei)?;
            datei.sync_all()?;
            drop(datei);
            ota::check_file(&neu, &eintrag)
        })()
    } else {
        ota::paket_laden(&m, &eintrag, &neu, |_| {})
    };
    let result = bereit.and_then(|()| einsetzen(&neu, &m.version, &eintrag.sha256));
    let _ = fs::remove_file(neu);
    result?;
    Ok(Some(m.version))
}

fn einsetzen(neu: &Path, version: &str, hash: &str) -> Result<()> {
    let ziel = sys::installed_exe();
    let dir = sys::install_dir();
    if !start_ok(installer::VERSION) {
        bail!("Die installierte Version hat sich geändert oder startet nicht.");
    }
    let s = Sicherung {
        vorher: installer::VERSION.into(),
        vorher_sha256: ota::file_sha256(&ziel)?,
        nachher: version.into(),
        nachher_sha256: hash.into(),
    };
    konfig::speichern(&dir.join(SICHERUNG), &s)?;
    rollback::tauschen(&ziel, neu, &dir.join(VORHER))?;
    match rollback::startpruefung(&s, || start_ok(version)) {
        Entscheidung::Nichts => {
            installer::version_eintragen(version)?;
            store::log(&format!("Update-Agent {version} installiert und gestartet."));
            Ok(())
        }
        Entscheidung::ZurueckAuf(_) => {
            let alt =
                zurueck(&s, version).context("Start fehlgeschlagen, Rückkehr zur vorherigen Version fehlgeschlagen")?;
            bail!("Version {version} startet nicht. Version {alt} wurde wiederhergestellt.")
        }
        _ => bail!("Start fehlgeschlagen, keine passende Sicherung vorhanden."),
    }
}

pub fn unattended() -> Result<Option<String>> {
    aktualisieren(None)
}

pub fn install_verified(from: &Path, _opts: &Options) -> Result<()> {
    aktualisieren(Some(from))?.context("Keine neuere freigegebene Version verfügbar.")?;
    Ok(())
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
            rollout: 100,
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
            rollout: 100,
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
