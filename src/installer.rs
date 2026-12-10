//! Selbstinstallation und Deinstallation.
//!
//! Installieren (Adminrechte):
//! - EXE nach C:\Program Files\UpdateAgent (geschützter Ort; Voraussetzung für den Task)
//! - Eintrag in "Apps & Features" (Version, Deinstallieren)
//! - Startmenü-Verknüpfung, optional Autostart und geplanter Task
//!
//! Deinstallieren entfernt all das wieder; Konfiguration und Log bleiben, außer mit `purge`.

use crate::ps::{self, CREATE_NO_WINDOW};
use crate::{autostart, schedule, store, sys};
use anyhow::{bail, Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNINSTALL_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UpdateAgent";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct Options {
    pub autostart: bool,
    pub start_menu: bool,
    /// Geplanter Task: (Uhrzeit HH:MM, Wochentag oder täglich)
    pub schedule: Option<(String, Option<String>)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            autostart: true,
            start_menu: true,
            schedule: None,
        }
    }
}

impl Options {
    /// Als Befehlszeilen-Argumente für `install-self` (für die Ausführung mit Adminrechten).
    pub fn to_args(&self) -> Vec<String> {
        let mut a = vec!["install-self".to_string()];
        if self.autostart {
            a.push("--autostart".into());
        }
        if !self.start_menu {
            a.push("--no-start-menu".into());
        }
        if let Some((time, day)) = &self.schedule {
            a.push("--schedule".into());
            a.push(time.clone());
            if let Some(d) = day {
                a.push("--day".into());
                a.push(d.clone());
            }
        }
        a
    }
}

fn start_menu_link() -> PathBuf {
    sys::program_data().join(r"Microsoft\Windows\Start Menu\Programs\Update-Agent.lnk")
}

/// Ist der Agent installiert? Dann die installierte Version.
pub fn installed_version() -> Option<String> {
    sys::installed_exe()
        .exists()
        .then(|| sys::reg_value(UNINSTALL_KEY, "DisplayVersion").unwrap_or_else(|| "?".into()))
}

fn reg(args: &[&str]) -> Result<()> {
    let mut cmd = Command::new(sys::system_tool("reg.exe"));
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, sys::MINUTE, "reg")?;
    if !out.status.success() {
        bail!("Registry: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn reg_sz(name: &str, value: &str) -> Result<()> {
    reg(&["add", UNINSTALL_KEY, "/v", name, "/t", "REG_SZ", "/d", value, "/f"])
}

fn reg_dword(name: &str, value: u32) -> Result<()> {
    reg(&["add", UNINSTALL_KEY, "/v", name, "/t", "REG_DWORD", "/d", &value.to_string(), "/f"])
}

/// Beendet andere laufende Instanzen der installierten EXE (z. B. im Tray), außer uns selbst
/// und optional `keep` (das Fenster, das die Deinstallation ausgelöst hat und sich selbst beendet).
fn stop_installed_instances(keep: Option<u32>) {
    let dir = sys::install_dir().display().to_string().replace('\'', "''");
    let _ = ps::run(&format!(
        "Get-Process update-agent -ErrorAction SilentlyContinue | \
         Where-Object {{ $_.Path -like '{dir}\\*' -and $_.Id -ne {pid} -and $_.Id -ne {keep} }} | Stop-Process -Force",
        pid = std::process::id(),
        keep = keep.unwrap_or(0)
    ));
}

/// Installiert die laufende EXE. Muss mit Adminrechten laufen.
pub fn install(opts: &Options) -> Result<PathBuf> {
    if !ps::is_admin() {
        bail!("Installieren braucht Administratorrechte.");
    }
    let src = std::env::current_exe()?;
    let dir = sys::install_dir();
    let dst = sys::installed_exe();
    std::fs::create_dir_all(&dir).context("Installationsordner konnte nicht angelegt werden")?;

    if !sys::same_path(&src, &dst) {
        stop_installed_instances(None);
        // Eine laufende EXE darf man nicht überschreiben, aber umbenennen.
        let old = dir.join("update-agent.old.exe");
        let _ = std::fs::remove_file(&old);
        if dst.exists() {
            std::fs::rename(&dst, &old).context("Vorhandene Version konnte nicht ersetzt werden")?;
        }
        std::fs::copy(&src, &dst).with_context(|| format!("Kopieren nach {} fehlgeschlagen", dst.display()))?;
        let _ = std::fs::remove_file(&old); // klappt nur, wenn die alte nicht mehr läuft
    }

    // Eintrag in "Apps & Features"
    let exe = dst.display().to_string();
    let size_kb = std::fs::metadata(&dst).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    reg_sz("DisplayName", "Update-Agent")?;
    reg_sz("DisplayVersion", VERSION)?;
    reg_sz("Publisher", "Update-Agent")?;
    reg_sz("InstallLocation", &dir.display().to_string())?;
    reg_sz("DisplayIcon", &exe)?;
    reg_sz("UninstallString", &format!("\"{exe}\" uninstall"))?;
    reg_sz("QuietUninstallString", &format!("\"{exe}\" uninstall --quiet"))?;
    reg_dword("NoModify", 1)?;
    reg_dword("NoRepair", 1)?;
    reg_dword("EstimatedSize", size_kb)?;

    // Startmenü
    if opts.start_menu {
        create_shortcut(&start_menu_link(), &dst)?;
    } else {
        let _ = std::fs::remove_file(start_menu_link());
    }

    // Autostart (zeigt auf die installierte EXE)
    autostart::set_for(&dst, opts.autostart)?;

    // Geplanter Task
    if let Some((time, day)) = &opts.schedule {
        crate::validate_time(time)?;
        schedule::create_for(&dst, time, day.as_deref())?;
    }

    store::log(&format!("Installiert: Version {VERSION} nach {}", dst.display()));
    Ok(dst)
}

fn create_shortcut(link: &Path, target: &Path) -> Result<()> {
    let esc = |p: &Path| p.display().to_string().replace('\'', "''");
    ps::run(&format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); \
         $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.Description = 'Update-Agent'; $s.Save()",
        esc(link),
        esc(target),
        esc(target.parent().unwrap_or(target))
    ))
    .map(|_| ())
    .context("Startmenü-Verknüpfung konnte nicht angelegt werden")
}

/// Entfernt den Agenten. Muss mit Adminrechten laufen.
pub fn uninstall(purge: bool, keep_pid: Option<u32>) -> Result<()> {
    if !ps::is_admin() {
        bail!("Deinstallieren braucht Administratorrechte.");
    }
    if schedule::exists() {
        schedule::remove()?;
    }
    let _ = autostart::set(false);
    let _ = std::fs::remove_file(start_menu_link());
    let _ = reg(&["delete", UNINSTALL_KEY, "/f"]);
    sys::reg_delete_key(crate::notify::APP_ID_KEY);
    stop_installed_instances(keep_pid);

    if purge {
        if let Some(d) = store::config_path().parent() {
            let _ = std::fs::remove_dir_all(d);
        }
        if let Some(d) = store::log_path().parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    } else {
        store::log("Deinstalliert (Konfiguration und Log behalten).");
    }

    // Programmordner löschen. Läuft die installierte EXE gerade selbst (z. B. aus
    // "Apps & Features" gestartet), kann sie sich nicht selbst löschen – dann erledigt
    // das ein kurzer Hintergrundbefehl, nachdem wir beendet sind.
    let dir = sys::install_dir();
    if sys::running_installed() {
        let cmd = format!(
            "ping 127.0.0.1 -n 6 > nul & rmdir /s /q \"{}\"",
            dir.display()
        );
        Command::new(sys::system_tool("cmd.exe"))
            .args(["/c", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("Programmordner konnte nicht zum Löschen vorgemerkt werden")?;
    } else if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("{} konnte nicht gelöscht werden", dir.display()))?;
    }
    Ok(())
}

/// Startet diese EXE mit den Argumenten neu – mit Adminrechten (UAC-Abfrage) – und wartet.
/// Gibt den Exit-Code zurück. Fehler, wenn die UAC-Abfrage abgebrochen wurde.
pub fn run_elevated(args: &[String]) -> Result<i32> {
    let exe = std::env::current_exe()?.display().to_string().replace('\'', "''");
    // Start-Process fügt die Argumente nur mit Leerzeichen zusammen – Werte mit
    // Leerzeichen (z. B. Pfade) daher selbst in Anführungszeichen setzen.
    let list = args
        .iter()
        .map(|a| {
            let a = if a.is_empty() || a.contains(' ') { format!("\"{a}\"") } else { a.clone() };
            format!("'{}'", a.replace('\'', "''"))
        })
        .collect::<Vec<_>>()
        .join(",");
    let out = ps::run_timeout(
        &format!(
            "$p = Start-Process -FilePath '{exe}' -ArgumentList {list} -Verb RunAs -WindowStyle Hidden -Wait -PassThru; \
             $p.ExitCode"
        ),
        30 * sys::MINUTE,
    )
    .context("Abgebrochen (keine Administratorrechte erteilt)")?;
    out.trim()
        .lines()
        .last()
        .and_then(|l| l.trim().parse().ok())
        .context("Unerwartete Antwort beim Start mit Adminrechten")
}

/// Startet die installierte EXE (Oberfläche) – aus einem nicht erhöhten Prozess heraus
/// läuft sie dann auch ohne Adminrechte.
pub fn launch_installed() -> Result<()> {
    Command::new(sys::installed_exe())
        .arg("gui")
        .spawn()
        .context("Installierte Version konnte nicht gestartet werden")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_to_args() {
        let o = Options {
            autostart: true,
            start_menu: false,
            schedule: Some(("03:00".into(), Some("SUN".into()))),
        };
        assert_eq!(
            o.to_args(),
            vec!["install-self", "--autostart", "--no-start-menu", "--schedule", "03:00", "--day", "SUN"]
        );
        assert_eq!(
            Options { autostart: false, ..Default::default() }.to_args(),
            vec!["install-self"]
        );
    }
}
