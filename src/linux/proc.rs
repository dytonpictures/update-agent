//! Prozesse, Rechte und feste Pfade unter Linux.
//!
//! Wie unter Windows (`sys.rs`): Programme nur über feste Pfade, nie über `PATH` oder eine Shell,
//! Argumente einzeln, jeder Prozess mit Zeitlimit.

use anyhow::{bail, Context, Result};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const APT_GET: &str = "/usr/bin/apt-get";
pub const SNAP: &str = "/usr/bin/snap";
pub const FLATPAK: &str = "/usr/bin/flatpak";
pub const PKEXEC: &str = "/usr/bin/pkexec";

/// Abfragen (Listen) dürfen nicht ewig hängen.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Installationen inkl. Download.
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// Gibt es das Programm am festen Pfad?
pub fn available(path: &str) -> bool {
    Path::new(path).is_file()
}

extern "C" {
    fn geteuid() -> u32;
}

/// Läuft der Prozess als root?
pub fn is_root() -> bool {
    unsafe { geteuid() == 0 }
}

/// Ruhige Umgebung für Paketverwaltungen: keine Rückfragen, feste Sprache für die Ausgabe.
fn quiet_env(cmd: &mut Command) {
    cmd.env("LC_ALL", "C.UTF-8")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin");
}

fn wait(child: &mut std::process::Child, timeout: Duration, what: &str) -> Result<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait()? {
            return Ok(st);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "{what} hat das Zeitlimit von {} Minuten überschritten",
                timeout.as_secs() / 60
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Programm ausführen und Ausgabe sammeln (mit Zeitlimit).
pub fn output(program: &str, args: &[&str], timeout: Duration, what: &str) -> Result<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    quiet_env(&mut cmd);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))?;
    let mut out = child.stdout.take().expect("stdout ist gepiped");
    let mut err = child.stderr.take().expect("stderr ist gepiped");
    let t_out = thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v
    });
    let t_err = thread::spawn(move || {
        let mut v = Vec::new();
        let _ = err.read_to_end(&mut v);
        v
    });
    let status = wait(&mut child, timeout, what)?;
    Ok(Output {
        status,
        stdout: t_out.join().unwrap_or_default(),
        stderr: t_err.join().unwrap_or_default(),
    })
}

/// Programm mit sichtbarer Ausgabe ausführen (Installationen), mit Zeitlimit.
pub fn status(program: &str, args: &[&str], timeout: Duration, what: &str) -> Result<ExitStatus> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    quiet_env(&mut cmd);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))?;
    wait(&mut child, timeout, what)
}

/// Liegt die laufende Datei an einem Ort, den nur root ändern kann? Nur dann darf sie sich über
/// `pkexec` mit Rootrechten starten (sonst könnte ein Benutzer die Datei vorher austauschen).
pub fn exe_is_protected(exe: &Path) -> bool {
    let owned_by_root_and_locked =
        |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.permissions().mode() & 0o022 == 0);
    owned_by_root_and_locked(exe)
        && exe
            .ancestors()
            .skip(1)
            .all(|dir| dir.as_os_str().is_empty() || owned_by_root_and_locked(dir))
}

/// Pfad der laufenden Datei (aufgelöst).
pub fn current_exe() -> Result<PathBuf> {
    std::env::current_exe()?
        .canonicalize()
        .context("Pfad der Programmdatei")
}

/// Eigene (geschützte) Datei mit Rootrechten starten – `pkexec` fragt nach dem Passwort.
pub fn run_as_root(args: &[String]) -> Result<ExitStatus> {
    let exe = current_exe()?;
    if !exe_is_protected(&exe) {
        bail!(
            "Für Rootrechte muss der Update-Agent installiert sein (z. B. /usr/bin/update-agent aus dem .deb-Paket). \
             Alternativ: sudo {} …",
            exe.display()
        );
    }
    if !available(PKEXEC) {
        bail!("pkexec fehlt (Paket „pkexec“ bzw. „policykit-1“) – alternativ mit sudo starten");
    }
    println!("\nFür System-Updates werden Rootrechte gebraucht – bitte das Passwort eingeben.");
    let mut a: Vec<&str> = vec![exe.to_str().context("Pfad ist kein gültiger Text")?];
    a.extend(args.iter().map(String::as_str));
    status(PKEXEC, &a, INSTALL_TIMEOUT + Duration::from_secs(600), "pkexec")
}

/// Muss neu gestartet werden? (Ubuntu legt dafür eine Datei an.)
pub fn reboot_required() -> bool {
    Path::new("/var/run/reboot-required").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_writable_files_are_not_protected() {
        let dir = std::env::temp_dir().join(format!("ua-prot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x");
        std::fs::write(&f, "x").unwrap();
        // Im Temp-Ordner und (als normaler Benutzer) nicht root-eigen: nie geschützt.
        assert!(!exe_is_protected(&f));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn system_programs_are_protected() {
        // /usr/bin gehört auf jedem normalen System root und ist für andere nicht beschreibbar.
        assert!(exe_is_protected(Path::new("/usr/bin/env")));
    }

    #[test]
    fn runs_with_timeout() {
        let out = output("/bin/sh", &["-c", "echo hallo"], Duration::from_secs(5), "sh").unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hallo");
        let err = output("/bin/sleep", &["5"], Duration::from_millis(300), "sleep").unwrap_err();
        assert!(format!("{err}").contains("Zeitlimit"));
    }
}
