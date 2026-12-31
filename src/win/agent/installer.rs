//! Selbstinstallation und Deinstallation.
//!
//! Installieren (Adminrechte):
//! - EXE nach C:\Program Files\UpdateAgent (geschützter Ort; Voraussetzung für den Task)
//! - Eintrag in "Apps & Features" (Version, Deinstallieren)
//! - Startmenü-Verknüpfung, optional Autostart und geplanter Task
//!
//! Deinstallieren entfernt all das wieder; Konfiguration und Log bleiben, außer mit `purge`.

use crate::win::agent::schedule;
use crate::win::daten::{ablage, store};
use crate::win::system::autostart;
use crate::win::system::ps::{self, CREATE_NO_WINDOW};
use crate::win::system::sys;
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
    /// Verknüpfung auf dem öffentlichen Desktop (für alle Benutzer)
    pub desktop: bool,
    /// Geplanter Task: (Uhrzeit HH:MM, Wochentag oder täglich)
    pub schedule: Option<(String, Option<String>)>,
    /// Diesen Prozess beim Ersetzen nicht beenden (der Aufrufer eines Selbst-Updates).
    pub keep_pid: Option<u32>,
    /// Benutzerbezogenes (Autostart in HKCU) NICHT anfassen – das erledigt der Aufrufer ohne
    /// Adminrechte. Bestätigt jemand die UAC-Abfrage mit einem anderen Admin-Konto, liefe der
    /// Admin-Teil sonst in dessen Profil.
    pub skip_user: bool,
    /// Laufende Agent-Prozesse beenden (Standard). Der geplante Task setzt `false`: Die laufende EXE wird
    /// nur umbenannt, die Oberfläche läuft weiter und startet sich später selbst neu – ohne Adminrechte.
    /// Nicht Teil von `to_args`.
    pub stop_running: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            autostart: true,
            start_menu: true,
            desktop: true,
            schedule: None,
            keep_pid: None,
            skip_user: false,
            stop_running: true,
        }
    }
}

impl Options {
    /// Optionen, die dem aktuellen Zustand entsprechen (für eine Neuinstallation beim Selbst-Update).
    /// Der geplante Task bleibt unangetastet – er zeigt auf denselben Pfad.
    pub fn current() -> Self {
        Self {
            autostart: autostart::is_enabled(),
            start_menu: start_menu_link().exists(),
            desktop: desktop_link().is_some_and(|l| l.exists()),
            ..Self::default()
        }
    }

    /// Benutzerbezogener Teil der Installation – im Prozess des eigentlichen Benutzers ausführen.
    pub fn apply_user_parts(&self) -> Result<()> {
        autostart::set_for(&sys::installed_exe(), self.autostart)
    }

    /// Als Befehlszeilen-Argumente für `install-self` (für die Ausführung mit Adminrechten).
    pub fn to_args(&self) -> Vec<String> {
        let mut a = vec!["install-self".to_string()];
        if self.autostart {
            a.push("--autostart".into());
        }
        if !self.start_menu {
            a.push("--no-start-menu".into());
        }
        if !self.desktop {
            a.push("--no-desktop".into());
        }
        if let Some((time, day)) = &self.schedule {
            a.push("--schedule".into());
            a.push(time.clone());
            if let Some(d) = day {
                a.push("--day".into());
                a.push(d.clone());
            }
        }
        if let Some(pid) = self.keep_pid {
            a.push("--keep-pid".into());
            a.push(pid.to_string());
        }
        if self.skip_user {
            a.push("--skip-user".into());
        }
        a
    }
}

fn start_menu_link() -> PathBuf {
    sys::program_data().join(r"Microsoft\Windows\Start Menu\Programs\Update-Agent.lnk")
}

/// Verknüpfung auf dem öffentlichen Desktop. Den Ordner fragt Windows selbst ab (Known Folder) –
/// nicht über %PUBLIC%, das jeder Benutzer umbiegen könnte (wir schreiben dort mit Adminrechten).
fn desktop_link() -> Option<PathBuf> {
    let dir = ps::run("[Environment]::GetFolderPath('CommonDesktopDirectory')").ok()?;
    let dir = dir.trim();
    (!dir.is_empty()).then(|| PathBuf::from(dir).join("Update-Agent.lnk"))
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

/// Beim Selbst-Update bleiben Verknüpfungen und Aufgaben erhalten.
pub(super) fn version_eintragen(version: &str) -> Result<()> {
    reg_sz("DisplayVersion", version)?;
    let kb = (std::fs::metadata(sys::installed_exe())?.len() / 1024) as u32;
    reg_dword("EstimatedSize", kb)
}

fn reg_dword(name: &str, value: u32) -> Result<()> {
    reg(&[
        "add",
        UNINSTALL_KEY,
        "/v",
        name,
        "/t",
        "REG_DWORD",
        "/d",
        &value.to_string(),
        "/f",
    ])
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
    install_from(&std::env::current_exe()?, opts)
}

/// Installiert `src` (z. B. eine geprüfte neue Version). Muss mit Adminrechten laufen.
pub fn install_from(src: &Path, opts: &Options) -> Result<PathBuf> {
    if !ps::is_admin() {
        bail!("Installieren braucht Administratorrechte.");
    }
    let src = src.to_path_buf();
    let dir = sys::install_dir();
    let dst = sys::installed_exe();
    std::fs::create_dir_all(&dir).context("Installationsordner konnte nicht angelegt werden")?;

    ablage::einrichten()?;

    if !sys::same_path(&src, &dst) {
        if opts.stop_running {
            stop_installed_instances(opts.keep_pid);
        }
        // Eine laufende EXE darf man nicht überschreiben, aber umbenennen.
        let old = dir.join("update-agent.old.exe");
        let _ = std::fs::remove_file(&old);
        let had_old = dst.exists();
        if had_old {
            std::fs::rename(&dst, &old).context("Vorhandene Version konnte nicht ersetzt werden")?;
        }
        if let Err(e) = std::fs::copy(&src, &dst) {
            // Nie ohne update-agent.exe zurücklassen: Startmenü, Autostart, Task und Apps & Features zeigen darauf.
            if had_old {
                let _ = std::fs::remove_file(&dst);
                let _ = std::fs::rename(&old, &dst);
            }
            return Err(e).with_context(|| format!("Kopieren nach {} fehlgeschlagen", dst.display()));
        }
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

    // Desktop – ein fehlendes Desktop-Symbol ist kein Grund, die Installation abzubrechen.
    match (desktop_link(), opts.desktop) {
        (Some(link), true) => {
            if let Err(e) = create_shortcut(&link, &dst) {
                store::log(&format!("Desktop-Verknüpfung nicht angelegt: {e:#}"));
            }
        }
        (Some(link), false) => {
            let _ = std::fs::remove_file(link);
        }
        (None, true) => store::log("Desktop-Verknüpfung nicht angelegt: Desktop-Ordner nicht ermittelbar."),
        (None, false) => {}
    }

    // Autostart (zeigt auf die installierte EXE)
    if !opts.skip_user {
        autostart::set_for(&dst, opts.autostart)?;
    }

    // Geplanter Task
    if let Some((time, day)) = &opts.schedule {
        schedule::validate_times(time)?;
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

/// Ein Schritt der Deinstallation.
pub type Step<'a> = Box<dyn FnOnce() -> Result<()> + 'a>;

/// Führt ALLE Schritte aus – ein Fehler hält die übrigen nicht auf. Gibt die Fehler zurück.
pub fn run_all_steps<'a>(steps: Vec<(&str, Step<'a>)>, mut on_step: impl FnMut(&str)) -> Vec<String> {
    let mut errors = Vec::new();
    for (name, step) in steps {
        on_step(name);
        if let Err(e) = step() {
            errors.push(format!("{name}: {e:#}"));
        }
    }
    errors
}

/// Nur eigene Programmdateien löschen. Daten anderer Konten bleiben immer erhalten.
const PROGRAMM_DATEIEN: &[&str] = &[
    "update-agent.old.exe",
    "update-agent.previous.exe",
    "update-agent.previous.json",
    "update-agent.ota.lock",
    crate::kern::rollback::SPERRLISTE,
    "update-agent.new.exe",
    "task.xml",
    "system.json",
    "kanal.txt",
    "update-agent.exe",
];

fn programm_entfernen(dir: &Path) -> Result<()> {
    for name in PROGRAMM_DATEIEN {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

/// Die laufende EXE erst nach Prozessende entfernen. Kein rekursives rmdir.
pub fn deferred_delete_cmd(dir: &Path) -> String {
    let d = dir.display();
    let ping = sys::system_tool("ping.exe");
    let ping = ping.display();
    let files = PROGRAMM_DATEIEN
        .iter()
        .map(|name| format!(r#""{d}\{name}""#))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        r#"for /l %i in (1,1,30) do (del /q {files} 2>nul & if exist "{d}\update-agent.exe" ("{ping}" 127.0.0.1 -n 3 >nul) else (rmdir "{d}" 2>nul & exit 0))"#
    )
}

/// `cmd /c <Löschbefehl>` – mit `raw_arg`, denn Rust würde die Anführungszeichen sonst als `\"`
/// übergeben, was cmd nicht versteht (der Pfad wäre kaputt und nichts würde gelöscht).
pub fn deferred_delete_command(dir: &Path) -> Command {
    let mut cmd = Command::new(sys::system_tool("cmd.exe"));
    cmd.args(["/d", "/c"]).raw_arg(deferred_delete_cmd(dir));
    cmd
}

/// Benutzerbezogener Teil der Deinstallation (HKCU, Profilordner) – im Prozess des eigentlichen
/// Benutzers ausführen, nicht im Admin-Teil (der könnte zu einem anderen Konto gehören).
pub fn remove_user_parts(purge: bool) -> Vec<String> {
    run_all_steps(
        vec![
            ("Autostart", Box::new(|| autostart::set(false)) as Step),
            (
                "Benachrichtigungs-ID",
                Box::new(|| {
                    sys::reg_delete_key(crate::win::system::notify::APP_ID_KEY);
                    Ok(())
                }),
            ),
            (
                "Konfiguration und Log",
                Box::new(move || {
                    if purge {
                        ablage::leeren()?;
                    } else {
                        store::log("Deinstalliert (Konfiguration und Log behalten).");
                    }
                    Ok(())
                }),
            ),
        ],
        |_| {},
    )
}

/// Entfernt den Agenten. Muss mit Adminrechten laufen. Mit `user_parts = false` bleiben
/// Autostart, Benachrichtigungs-ID und Profilordner dem Aufrufer überlassen ([`remove_user_parts`]).
pub fn uninstall(purge: bool, keep_pid: Option<u32>, user_parts: bool) -> Result<()> {
    if !ps::is_admin() {
        bail!("Deinstallieren braucht Administratorrechte.");
    }
    let dir = sys::install_dir();
    let mut steps: Vec<(&str, Step)> = vec![
        (
            "Automatische Updates (Aufgabenplanung)",
            Box::new(|| if schedule::exists() { schedule::remove() } else { Ok(()) }),
        ),
        (
            "Startmenü-Verknüpfung",
            Box::new(|| {
                let link = start_menu_link();
                if link.exists() {
                    std::fs::remove_file(&link).context("Verknüpfung konnte nicht gelöscht werden")?;
                }
                Ok(())
            }),
        ),
        (
            "Desktop-Verknüpfung",
            Box::new(|| {
                if let Some(link) = desktop_link().filter(|l| l.exists()) {
                    std::fs::remove_file(&link).context("Verknüpfung konnte nicht gelöscht werden")?;
                }
                Ok(())
            }),
        ),
        (
            "Eintrag in Apps & Features",
            Box::new(|| {
                if sys::reg_value(UNINSTALL_KEY, "DisplayName").is_some() {
                    reg(&["delete", UNINSTALL_KEY, "/f"])?;
                }
                Ok(())
            }),
        ),
        (
            "Laufende Instanzen",
            Box::new(move || {
                stop_installed_instances(keep_pid);
                Ok(())
            }),
        ),
    ];
    let mut user_errors = Vec::new();
    if user_parts {
        user_errors = remove_user_parts(purge);
    }
    // Programmordner zuletzt. Läuft die installierte EXE gerade selbst (z. B. aus "Apps & Features"
    // oder dem Fenster), kann sie sich nicht selbst löschen – dann erledigt das ein Hintergrundbefehl,
    // sobald sie beendet ist.
    let dir2 = dir.clone();
    steps.push((
        "Programmordner",
        Box::new(move || {
            if sys::running_installed() {
                deferred_delete_command(&dir2)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .context("Programmordner konnte nicht zum Löschen vorgemerkt werden")?;
            } else if dir2.exists() {
                programm_entfernen(&dir2)
                    .with_context(|| format!("{} konnte nicht gelöscht werden", dir2.display()))?;
            }
            Ok(())
        }),
    ));
    let mut errors = run_all_steps(steps, |_| {});
    errors.extend(user_errors);
    if !errors.is_empty() {
        let msg = format!("Deinstallation unvollständig – {}", errors.join("; "));
        store::log(&msg);
        bail!(msg);
    }
    Ok(())
}

/// Startet diese EXE mit den Argumenten neu – mit Adminrechten (UAC-Abfrage) – und wartet.
/// Gibt den Exit-Code zurück. Fehler, wenn die UAC-Abfrage abgebrochen wurde.
pub fn run_elevated(args: &[String]) -> Result<i32> {
    run_elevated_exe(&std::env::current_exe()?, args)
}

/// Wie [`run_elevated`], aber für eine andere EXE (z. B. die installierte, geschützte Kopie).
/// Wartet ohne eigenes kurzes Zeitlimit: lange Windows-Updates dürfen durchlaufen, ohne als
/// „abgebrochen“ zu gelten. „Abgebrochen“ heißt nur noch: UAC-Abfrage abgelehnt.
pub fn run_elevated_exe(exe: &Path, args: &[String]) -> Result<i32> {
    sys::run_as_admin(exe, args)
}

/// Startet die installierte EXE nach einer Installation oder einem Update – nur im Infobereich,
/// ohne dass sich das Fenster öffnet (#12). Aus einem nicht erhöhten Prozess heraus läuft sie dann
/// auch ohne Adminrechte. Das Fenster öffnet sich nur auf ausdrücklichen Wunsch (Startmenü, Symbol).
pub fn launch_installed() -> Result<()> {
    launch_installed_with(true)
}

/// Hinweis nach der ersten Installation: Wo ist der Agent jetzt?
pub fn welcome_toast() {
    crate::win::system::notify::toast(
        "Update-Agent ist bereit",
        "Er läuft jetzt im Infobereich unten rechts. Ein Klick auf das Symbol öffnet das Fenster.",
    );
}

/// Startet die installierte Version, mit `tray` nur im Infobereich (ohne Fenster).
pub fn launch_installed_with(tray: bool) -> Result<()> {
    let mut cmd = Command::new(sys::installed_exe());
    cmd.arg("gui");
    if tray {
        cmd.arg("--tray");
    }
    cmd.spawn()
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
            desktop: true,
            schedule: Some(("03:00".into(), Some("SUN".into()))),
            keep_pid: None,
            skip_user: false,
            stop_running: true,
        };
        assert_eq!(
            o.to_args(),
            vec![
                "install-self",
                "--autostart",
                "--no-start-menu",
                "--schedule",
                "03:00",
                "--day",
                "SUN"
            ]
        );
        assert_eq!(
            Options {
                autostart: false,
                ..Default::default()
            }
            .to_args(),
            vec!["install-self"]
        );
    }

    #[test]
    fn keeps_calling_process_alive_on_self_update() {
        let o = Options {
            autostart: true,
            keep_pid: Some(4711),
            ..Default::default()
        };
        assert_eq!(o.to_args(), vec!["install-self", "--autostart", "--keep-pid", "4711"]);
    }

    #[test]
    fn uninstall_continues_after_a_failed_step() {
        let mut done = Vec::new();
        let errors = run_all_steps(
            vec![
                (
                    "Geplanter Task",
                    Box::new(|| anyhow::bail!("Zugriff verweigert")) as Step,
                ),
                ("Startmenü", Box::new(|| Ok(()))),
                ("Programmordner", Box::new(|| Ok(()))),
            ],
            |name| done.push(name.to_string()),
        );
        assert_eq!(done, vec!["Geplanter Task", "Startmenü", "Programmordner"]);
        assert_eq!(errors, vec!["Geplanter Task: Zugriff verweigert".to_string()]);
    }

    #[test]
    fn elevated_part_can_leave_user_settings_to_the_caller() {
        let o = Options {
            autostart: true,
            skip_user: true,
            ..Default::default()
        };
        // Autostart wird trotzdem mitgegeben (für Aufrufe ohne Aufteilung), der Admin-Teil überspringt ihn.
        assert_eq!(o.to_args(), vec!["install-self", "--autostart", "--skip-user"]);
    }

    #[test]
    fn programm_entfernen_behaelt_daten() {
        let dir = std::env::temp_dir().join(format!("ua-uninstall-{}", std::process::id()));
        let konto = dir.join("Daten").join("Konto");
        std::fs::create_dir_all(&konto).unwrap();
        std::fs::write(konto.join("config.json"), b"{}").unwrap();
        std::fs::write(dir.join("system.json"), b"{}").unwrap();
        programm_entfernen(&dir).unwrap();
        assert!(!dir.join("system.json").exists());
        assert!(konto.join("config.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Echter Lauf: Eine Datei ist 3 s gesperrt (wie eine noch laufende EXE). Der Befehl muss
    /// warten und den Ordner danach löschen. Nur ein Temp-Ordner, nichts im Programmordner.
    #[test]
    fn deferred_delete_waits_for_locked_file_and_removes_folder() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("update-agent-test-loeschen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("update-agent.exe");
        std::fs::write(&file, b"x").unwrap();
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(3));
            drop(locked);
        });

        let start = std::time::Instant::now();
        // Genau der Befehl, den die Deinstallation startet.
        let status = deferred_delete_command(&dir).status().unwrap();
        release.join().unwrap();

        assert!(status.success());
        assert!(!dir.exists(), "Ordner wurde nicht gelöscht");
        assert!(
            start.elapsed() >= std::time::Duration::from_secs(2),
            "hat nicht gewartet"
        );
    }

    #[test]
    fn desktop_shortcut_can_be_switched_off() {
        assert!(
            !Options::default().to_args().contains(&"--no-desktop".to_string()),
            "Standard: Desktop-Symbol an"
        );
        let o = Options {
            desktop: false,
            ..Default::default()
        };
        assert!(o.to_args().contains(&"--no-desktop".to_string()));
    }
}
