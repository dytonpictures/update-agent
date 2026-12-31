//! Je Windows-Konto ein privater Ordner unter dem geschützten Installationspfad.
use crate::win::system::{ps, sys};
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::{Authorization::ConvertSidToStringSidA, GetTokenInformation, TokenUser, TOKEN_USER};

/// Prozessidentität aus Windows, unabhängig von Benutzername und Umgebungsvariablen.
pub fn sid() -> Option<&'static str> {
    static SID: OnceLock<Option<String>> = OnceLock::new();
    SID.get_or_init(|| {
        // GetCurrentProcessToken() ist das Windows-Pseudohandle -4. Der ausgerichtete
        // Puffer fasst TOKEN_USER und eine SID (höchstens 68 Byte).
        let mut buf = [0usize; 32];
        let mut len = 0;
        let mut text = std::ptr::null_mut();
        unsafe {
            if GetTokenInformation(
                -4isize as _,
                TokenUser,
                buf.as_mut_ptr().cast(),
                std::mem::size_of_val(&buf) as u32,
                &mut len,
            ) == 0
            {
                return None;
            }
            let user = &*buf.as_ptr().cast::<TOKEN_USER>();
            if ConvertSidToStringSidA(user.User.Sid, &mut text) == 0 {
                return None;
            }
            let value = std::ffi::CStr::from_ptr(text.cast()).to_str().ok().map(str::to_owned);
            LocalFree(text.cast());
            value
        }
    })
    .as_deref()
}

/// Nur mit Adminrechten. ProfileList stammt aus HKLM, auch wenn
/// die UAC-Abfrage mit einem anderen Konto bestätigt wurde. Der Ordner selbst bleibt
/// im Besitz des Installers. Der Benutzer darf Dateien anlegen, ändern und löschen,
/// aber weder Unterordner anlegen noch den Profilordner ersetzen.
pub fn einrichten() -> Result<()> {
    if !sys::is_admin() {
        bail!("Die Datenablage erfordert zur Einrichtung Administratorrechte.");
    }
    let dir = sys::install_dir();
    let root = dir.join("Daten");
    if sys::link_on_path(&root).is_some() {
        bail!("Verknüpfung im Datenpfad");
    }
    fs::create_dir_all(&root)?;
    if !dir.join("system.json").try_exists()? {
        crate::kern::konfig::kanal_speichern(&dir, crate::kern::konfig::kanal(&dir))?;
    }
    profile(&root)
}

fn profile(root: &Path) -> Result<()> {
    let script = include_str!("datenordner.ps1").replace("__ROOT__", &root.display().to_string().replace('\'', "''"));
    ps::run(&script).context("Datenordner konnten nicht eingerichtet werden")?;
    Ok(())
}

fn alt(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(sys::local_app_data)
        .unwrap_or_else(std::env::temp_dir)
        .join("update-agent")
}

const DATEIEN: &[&str] = &[
    "config.json",
    "app.ron",
    "update-agent.log",
    "update-agent.groesse.json",
    "update-agent.log.1",
    "update-agent-debug.log",
    "update-agent-debug.log.1",
    "icon.png",
    "state.json",
];

pub(super) fn bisher(name: &str) -> PathBuf {
    match name {
        "config.json" | "config.json.tmp" => alt("APPDATA"),
        "app.ron" => alt("APPDATA").join("data"),
        _ => alt("LOCALAPPDATA"),
    }
    .join(name)
}

fn uebernehmen(quelle: &Path, ziel: &Path) -> io::Result<()> {
    if ziel.try_exists()? || !quelle.try_exists()? {
        return Ok(());
    }
    if sys::link_on_path(quelle).is_some() || sys::link_on_path(ziel).is_some() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut src = fs::File::open(quelle)?;
    let meta = src.metadata()?;
    if !meta.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    // Erst vollständig schreiben. Unter Windows ersetzt rename ein vorhandenes Ziel,
    // daher hier über einen exklusiv angelegten Hardlink veröffentlichen.
    let tmp = ziel.with_added_extension(format!("{}.tmp", std::process::id()));
    let mut dst = fs::File::create_new(&tmp)?;
    let result = (|| {
        io::copy(&mut src, &mut dst)?;
        dst.set_modified(meta.modified()?)?;
        drop(dst);
        match fs::hard_link(&tmp, ziel) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
            r => r,
        }
    })();
    let _ = fs::remove_file(tmp);
    result
}

pub fn eingerichtet() -> Option<PathBuf> {
    let path = sys::install_dir().join("Daten").join(sid()?);
    (path.is_dir() && sys::link_on_path(&path).is_none()).then_some(path)
}

pub fn datei(name: &str) -> PathBuf {
    // Ein Prozess bleibt auf derselben Ablage, auch während einer Installation.
    static ORDNER: OnceLock<Option<PathBuf>> = OnceLock::new();
    let root = ORDNER.get_or_init(|| {
        let path = eingerichtet()?;
        if !path.join("state.json").exists() {
            for file in DATEIEN {
                uebernehmen(&bisher(file), &path.join(file)).ok()?;
            }
        }
        Some(path)
    });
    root.as_ref().map_or_else(|| bisher(name), |p| p.join(name))
}

/// Nur bekannte Dateien des aufrufenden Kontos entfernen. Nie rekursiv über Profile gehen.
pub fn leeren() -> Result<()> {
    let root = eingerichtet();
    for name in DATEIEN.iter().copied().chain([
        "config.json.tmp",
        "failures.json.tmp",
        "last-version.txt",
        "failures.json",
        "letzte-suche",
        "report-id.txt",
        "problem.txt",
    ]) {
        for p in root.iter().map(|d| d.join(name)).chain([bisher(name)]) {
            if sys::link_on_path(&p).is_some() {
                bail!("Verknüpfung in {}", p.display());
            }
            match fs::remove_file(&p) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    return Err(e).with_context(|| format!("{} konnte nicht gelöscht werden", p.display()))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uebernahme_erhaelt_zeit_und_ueberschreibt_nichts() {
        let dir = std::env::temp_dir().join(format!("ua-migration-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let alt = dir.join("alt");
        let neu = dir.join("neu");
        fs::write(&alt, b"original").unwrap();
        uebernehmen(&alt, &neu).unwrap();
        assert_eq!(
            fs::metadata(&alt).unwrap().modified().unwrap(),
            fs::metadata(&neu).unwrap().modified().unwrap()
        );
        fs::write(&neu, b"geandert").unwrap();
        uebernehmen(&alt, &neu).unwrap();
        assert_eq!(fs::read(&neu).unwrap(), b"geandert");
        assert_eq!(fs::read(&alt).unwrap(), b"original");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn profil_aus_windows_token_ist_beschreibbar() {
        // Der Test verändert weder Program Files noch die tatsächlichen Profildaten.
        if !sys::is_admin() {
            return;
        }
        let root = std::env::temp_dir().join(format!("ua-profile-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        profile(&root).unwrap();
        let konto = root.join(sid().unwrap());
        assert!(konto.is_dir());
        let datei = konto.join("config.json");
        crate::kern::konfig::speichern(&datei, &serde_json::json!({"schema_version":1})).unwrap();
        profile(&root).unwrap();
        assert!(datei.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sid_ordner_ist_keine_task_quelle() {
        let id = sid().unwrap();
        assert!(id.starts_with("S-1-"));
        let path = sys::install_dir().join("Daten").join(id).join("update-agent.exe");
        assert!(!sys::exe_is_protected(&path));
    }
}
