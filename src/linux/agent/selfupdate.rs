//! Selbst-Update unter Linux – gleiches Prinzip wie unter Windows (`ota.rs`, `selfupdate.rs`):
//! signiertes Manifest (`manifest-linux.json`) aus dem öffentlichen Release, nur neuere Versionen,
//! Größe und SHA256 aus dem Manifest. Installiert wird nur als root: Der Root-Teil lädt und prüft das
//! Manifest selbst (nie Werte vom Aufrufer), lädt das Paket in einen Ordner, der nur root gehört,
//! und installiert es mit apt. Der Kanal (stable/beta) steht in `/etc/update-agent/kanal.txt`
//! („beta“ gibt mehr frei – darf darum nie aus dem Benutzerordner kommen).

use crate::kern::ota::{self, FileEntry, Manifest, Platform};
use crate::kern::version::is_newer;
use crate::linux::log;
use crate::linux::quellen::apt;
use crate::linux::system::proc;
use anyhow::{bail, Context, Result};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

const CHANNEL_FILE: &str = "/etc/update-agent/kanal.txt";
const CACHE_DIR: &str = "/var/cache/update-agent";

/// Ergebnis der Suche nach einer neuen Version des Agenten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    /// Neue Version (Nummer)
    Available(String),
    /// Dieser Build hat keinen öffentlichen Schlüssel – Agent-Updates sind aus.
    NotConfigured,
    Failed(String),
}

fn channel_is_beta(text: Option<&str>) -> bool {
    text.is_some_and(|t| t.trim().eq_ignore_ascii_case("beta"))
}

/// Kanal „Beta“ (auch Vorabversionen)? Nur aus der Datei, die root gehört.
pub fn beta() -> bool {
    channel_is_beta(std::fs::read_to_string(CHANNEL_FILE).ok().as_deref())
}

/// Kanal ändern (nur als root).
pub fn set_beta(beta: bool) -> Result<()> {
    if !proc::is_root() {
        bail!(
            "Den Kanal ändern geht nur mit Rootrechten: sudo update-agent channel {}",
            name(beta)
        );
    }
    let path = Path::new(CHANNEL_FILE);
    std::fs::create_dir_all(path.parent().expect("hat einen Ordner"))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, name(beta))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn name(beta: bool) -> &'static str {
    if beta {
        "beta"
    } else {
        "stable"
    }
}

/// Gibt es eine neuere Version? (ohne Rootrechte)
pub fn check() -> Check {
    if ota::public_key().is_none() {
        return Check::NotConfigured;
    }
    match ota::latest_for_platform(Platform::Linux, beta()) {
        Ok(m) if is_newer(&m.version, crate::VERSION) => Check::Available(m.version),
        Ok(_) => Check::UpToDate,
        Err(e) => Check::Failed(format!("{e:#}")),
    }
}

/// Eintrag aus dem geprüften Manifest, den dieser Rechner installieren darf: nur eine neuere
/// Version und nur das Paket für diesen Prozessor. `None`: schon aktuell.
fn expected_entry(m: &Manifest, current: &str, arch: &str) -> Result<Option<FileEntry>> {
    if !is_newer(&m.version, current) {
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
    if !meta.is_dir() || meta.uid() != 0 {
        bail!("{CACHE_DIR} ist kein Ordner von root – Update abgebrochen");
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// Als root: neueste Version laden, prüfen und installieren. `Ok(None)`: schon aktuell.
/// Lädt und prüft das signierte Manifest selbst – nimmt nichts vom Aufrufer.
pub fn install_as_root() -> Result<Option<String>> {
    if !proc::is_root() {
        bail!("Dieser Teil braucht Rootrechte");
    }
    let exe = std::env::current_exe()?;
    if !proc::exe_is_protected(&exe) {
        bail!("Selbst-Update nur aus dem installierten Paket (/usr/bin/update-agent)");
    }
    let m = ota::latest_for_platform(Platform::Linux, beta()).context("Signiertes Manifest nicht verfügbar")?;
    let Some(entry) = expected_entry(&m, crate::VERSION, std::env::consts::ARCH)? else {
        return Ok(None);
    };
    let file = cache_dir()?.join(&entry.file);
    let _ = std::fs::remove_file(&file);
    let result = ota::download(
        &ota::version_url(&m.version, &entry.file),
        entry.size + 1024 * 1024,
        &file,
    )
    .and_then(|()| ota::check_file(&file, &entry))
    .and_then(|()| apt::install_local(&file));
    let _ = std::fs::remove_file(&file);
    result?;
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
    fn channel_is_stable_unless_file_says_beta() {
        assert!(!channel_is_beta(None));
        assert!(channel_is_beta(Some("Beta\n")));
        assert!(!channel_is_beta(Some("nightly")));
    }

    #[test]
    fn only_newer_package_for_this_processor() {
        let e = expected_entry(&manifest("0.5.0"), "0.4.9", "x86_64").unwrap().unwrap();
        assert_eq!(e.file, "update-agent_0.5.0_amd64.deb");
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
