//! Selbst-Update unter Linux – gleiches Prinzip wie unter Windows (`ota.rs`, `selfupdate.rs`):
//! signiertes Manifest (`manifest-linux.json`) aus dem öffentlichen Release, nur neuere Versionen,
//! Größe und SHA256 aus dem Manifest. Installiert wird nur als root: Der Root-Teil lädt und prüft das
//! Manifest selbst (nie Werte vom Aufrufer), lädt das Paket in einen Ordner, der nur root gehört,
//! und installiert es mit apt. Der Kanal (stable/beta/early-access) steht in `/etc/update-agent/system.json`
//! („beta“ gibt mehr frei – darf darum nie aus dem Benutzerordner kommen).

use crate::kern::kanal::Kanal;
use crate::kern::ota::{self, FileEntry, Manifest, Platform};
use crate::kern::version::is_newer;
use crate::kern::{
    konfig,
    rollback::{self, Entscheidung, Sicherung},
};
use crate::linux::log;
use crate::linux::quellen::apt;
use crate::linux::system::proc;
use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

const EXE: &str = "/usr/bin/update-agent";
const SYSTEM_DIR: &str = "/etc/update-agent";
const CACHE_DIR: &str = "/var/cache/update-agent";

pub const OHNE_MANIFEST: &str = "Im Kanal Stabil gibt es für die aktuelle Freigabe noch kein signiertes Linux-Manifest. Der Agent bleibt bei der installierten Version.";

/// Ergebnis der Suche nach einer neuen Version des Agenten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    /// Neue Version (Nummer)
    Available(String),
    /// Dieser Build hat keinen öffentlichen Schlüssel – Agent-Updates sind aus.
    NotConfigured,
    OhneManifest,
    Failed(String),
}

/// Nur die systemweite, root-eigene Datei darf zusätzliche Kanäle freischalten.
pub fn channel() -> Kanal {
    crate::kern::konfig::kanal(Path::new(SYSTEM_DIR))
}

pub fn set_channel(kanal: Kanal) -> Result<()> {
    if !proc::is_root() {
        bail!(
            "Den Kanal ändern geht nur mit Rootrechten: sudo update-agent channel {}",
            kanal.name()
        );
    }
    crate::kern::konfig::kanal_speichern(Path::new(SYSTEM_DIR), kanal)
}

/// Gibt es eine neuere Version? (ohne Rootrechte)
pub fn check() -> Check {
    if ota::public_key().is_none() {
        return Check::NotConfigured;
    }
    let liste = match rollback::sperren(Path::new(SYSTEM_DIR)) {
        Ok(liste) => liste,
        Err(e) => return Check::Failed(format!("{e:#}")),
    };
    let kanal = channel();
    match ota::latest_for_platform(Platform::Linux, kanal) {
        Ok(m)
            if is_newer(&m.version, crate::VERSION)
                && m.freigegeben()
                && !rollback::ist_gesperrt(&m.version, &liste) =>
        {
            Check::Available(m.version)
        }
        Ok(_) => Check::UpToDate,
        Err(e) if kanal == Kanal::Stabil && e.to_string().contains("404") && ota::ohne_linux_manifest() => {
            Check::OhneManifest
        }
        Err(e) => Check::Failed(format!("{e:#}")),
    }
}

/// Eintrag aus dem geprüften Manifest, den dieser Rechner installieren darf: nur eine neuere
/// Version und nur das Paket für diesen Prozessor. `None`: schon aktuell.
fn expected_entry(m: &Manifest, current: &str, arch: &str) -> Result<Option<FileEntry>> {
    if !is_newer(&m.version, current) || !m.freigegeben() {
        return Ok(None);
    }
    let Some(deb_arch) = ota::linux_arch(arch) else {
        bail!("Für diesen Prozessor ({arch}) gibt es noch kein Paket");
    };
    let entry = m
        .files
        .iter()
        .find(|f| f.arch == deb_arch)
        .with_context(|| format!("Im Manifest fehlt das Linux-Paket für {deb_arch}"))?;
    Ok(Some(entry.clone()))
}

/// Ordner für das geladene Paket: gehört root, nur für root lesbar, keine Verknüpfung.
fn cache_dir() -> Result<PathBuf> {
    let dir = PathBuf::from(CACHE_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("{CACHE_DIR} konnte nicht angelegt werden"))?;
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || !proc::exe_is_protected(&dir) || meta.uid() != 0 {
        bail!("{CACHE_DIR} ist kein Ordner von root – Update abgebrochen");
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// Nur das beim letzten erfolgreichen Selbst-Update geprüfte Paket
/// aufbewahren. Seine Zuordnung zur Programmdatei steht im selben Root-Ordner.
#[derive(serde::Serialize, serde::Deserialize)]
struct Paket {
    version: String,
    datei: FileEntry,
    programm_sha256: String,
}

fn gesichertes_paket(dir: &Path, programm_sha256: &str) -> Option<FileEntry> {
    let pfad = dir.join("letztes.deb");
    let info: Paket = serde_json::from_slice(&fs::read(dir.join("letztes.json")).ok()?).ok()?;
    if info.version != crate::VERSION
        || info.programm_sha256 != programm_sha256
        || !fs::symlink_metadata(&pfad).ok()?.is_file()
        || !proc::exe_is_protected(&pfad)
    {
        return None;
    }
    ota::check_file(&pfad, &info.datei).ok()?;
    Some(info.datei)
}

fn start_ok(version: &str) -> bool {
    proc::exe_is_protected(Path::new(EXE))
        && proc::output(EXE, &["--version"], Duration::from_secs(30), "Startprüfung").is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == format!("update-agent {version}")
        })
}

fn wiederherstellen(dir: &Path, sicherung: &Sicherung, datei: &FileEntry) -> Result<()> {
    let pfad = dir.join("letztes.deb");
    ota::check_file(&pfad, datei)?;
    // Seit dem Update darf kein fremder Paketlauf die Version verändert haben.
    let version = proc::output(
        "/usr/bin/dpkg-query",
        &["-W", "-f=${Version}", "update-agent"],
        Duration::from_secs(30),
        "Paketversion",
    )?;
    if !version.status.success() || version.stdout != sicherung.nachher.as_bytes() {
        bail!("Die installierte Paketversion hat sich geändert.");
    }
    let status = proc::status(
        proc::APT_GET,
        &[
            "install",
            "-y",
            "--no-download",
            "--no-remove",
            "--allow-downgrades",
            "-o",
            "Dpkg::Options::=--force-confold",
            "--",
            pfad.to_str().context("Ungültiger Paketpfad")?,
        ],
        proc::INSTALL_TIMEOUT,
        "Vorheriges Paket wiederherstellen",
    )?;
    if !status.success() || ota::file_sha256(Path::new(EXE))? != sicherung.vorher_sha256 || !start_ok(&sicherung.vorher)
    {
        bail!("Das vorige Paket konnte nicht wiederhergestellt werden.");
    }
    Ok(())
}

/// Als root: neueste Version laden, prüfen und installieren. `Ok(None)`: schon aktuell.
/// Lädt und prüft das signierte Manifest selbst – nimmt nichts vom Aufrufer.
pub fn install_as_root() -> Result<Option<String>> {
    mit_fortschritt(|_| {})
}

pub fn mit_fortschritt(melden: impl FnMut(ota::Fortschritt)) -> Result<Option<String>> {
    if !proc::is_root() {
        bail!("Dieser Teil braucht Rootrechte");
    }
    let exe = std::env::current_exe()?;
    if exe != Path::new(EXE) || !proc::exe_is_protected(&exe) {
        bail!("Selbst-Update nur aus dem installierten Paket (/usr/bin/update-agent)");
    }
    let m = ota::latest_for_platform(Platform::Linux, channel()).context("Signiertes Manifest nicht verfügbar")?;
    let Some(entry) = expected_entry(&m, crate::VERSION, std::env::consts::ARCH)? else {
        return Ok(None);
    };
    if rollback::ist_gesperrt(&m.version, &rollback::sperren(Path::new(SYSTEM_DIR))?) {
        return Ok(None);
    }
    let dir = cache_dir()?;
    let sperre = fs::File::open(&dir)?;
    sperre.try_lock().context("Ein Agent-Update läuft bereits.")?;
    if replaced_on_disk() {
        bail!("Die Programmdatei wurde bereits ersetzt.");
    }
    let vorher = ota::file_sha256(&exe)?;
    let paket = gesichertes_paket(&dir, &vorher);
    let file = dir.join(&entry.file);
    let result = ota::paket_laden(&m, &entry, &file, melden).and_then(|()| {
        if replaced_on_disk() || !start_ok(crate::VERSION) {
            bail!("Die bisherige Version hat sich geändert oder startet nicht.");
        }
        apt::install_local(&file)
    });
    if let Err(e) = result {
        let _ = fs::remove_file(file);
        return Err(e);
    }
    let s = Sicherung {
        vorher: crate::VERSION.into(),
        vorher_sha256: vorher,
        nachher: m.version.clone(),
        nachher_sha256: entry.sha256.clone(),
    };
    if rollback::startpruefung(&s, || start_ok(&m.version)) != Entscheidung::Nichts {
        let _ = fs::remove_file(file);
        let sperren = rollback::sperren_hinzufuegen(Path::new(SYSTEM_DIR), &m.version);
        let alt = paket.context("Start fehlgeschlagen. Noch kein geprüftes früheres Paket vorhanden.")?;
        wiederherstellen(&dir, &s, &alt)?;
        sperren.context("Vorige Version wiederhergestellt, Sperrliste konnte nicht gespeichert werden")?;
        bail!(
            "Version {} startet nicht. Version {} wurde wiederhergestellt.",
            m.version,
            crate::VERSION
        );
    }
    let info = Paket {
        version: m.version.clone(),
        datei: entry,
        programm_sha256: ota::file_sha256(&exe)?,
    };
    fs::rename(file, dir.join("letztes.deb"))?;
    konfig::speichern(&dir.join("letztes.json"), &info)?;
    log(&format!("Agent aktualisiert: {} -> {}", crate::VERSION, m.version));
    Ok(Some(m.version))
}

/// Läuft noch die alte Programmdatei (das Paket wurde inzwischen ersetzt)? Dann sollten sich
/// Fenster und Tray neu starten, sobald nichts mehr läuft.
pub fn replaced_on_disk() -> bool {
    std::fs::read_link("/proc/self/exe").is_ok_and(|p| exe_was_replaced(&p))
}

fn exe_was_replaced(link: &Path) -> bool {
    link.to_string_lossy().ends_with(" (deleted)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str) -> Manifest {
        Manifest {
            product: ota::PRODUCT_LINUX.into(),
            version: version.into(),
            rollout: 100,
            notes: String::new(),
            files: ["amd64", "arm64"]
                .map(|arch| FileEntry {
                    arch: arch.into(),
                    file: ota::deb_name(version, arch),
                    sha256: "0".repeat(64),
                    size: 10,
                })
                .into(),
        }
    }

    #[test]
    fn only_newer_package_for_this_processor() {
        let e = expected_entry(&manifest("0.5.0"), "0.4.9", "x86_64").unwrap().unwrap();
        assert_eq!(e.file, "update-agent_0.5.0_amd64.deb");
        let mut gestoppt = manifest("0.5.0");
        gestoppt.rollout = 0;
        assert!(expected_entry(&gestoppt, "0.4.9", "x86_64").unwrap().is_none());
        // Gleiche oder ältere Version: nichts zu tun.
        assert!(expected_entry(&manifest("0.4.9"), "0.4.9", "x86_64").unwrap().is_none());
        assert!(expected_entry(&manifest("0.4.8"), "0.4.9", "x86_64").unwrap().is_none());
        // ARM64 bekommt das ARM-Paket, nie das für x86.
        let e = expected_entry(&manifest("0.5.0"), "0.4.9", "aarch64").unwrap().unwrap();
        assert_eq!(e.file, "update-agent_0.5.0_arm64.deb");
        // Anderer Prozessor: kein Paket.
        assert!(expected_entry(&manifest("0.5.0"), "0.4.9", "armv7l").is_err());
        // Fehlt das Paket für diesen Prozessor im Manifest, bricht das Update ab.
        let mut nur_x86 = manifest("0.5.0");
        nur_x86.files.retain(|f| f.arch == "amd64");
        assert!(expected_entry(&nur_x86, "0.4.9", "aarch64").is_err());
    }

    #[test]
    fn notices_replaced_program_file() {
        assert!(exe_was_replaced(Path::new("/usr/bin/update-agent (deleted)")));
        assert!(!exe_was_replaced(Path::new("/usr/bin/update-agent")));
    }
}
