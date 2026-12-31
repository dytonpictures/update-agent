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
/// Für das Selbst-Update (Manifest und Paket laden), wie unter Windows `curl.exe` aus System32.
pub const CURL: &str = "/usr/bin/curl";
pub const SYSTEMCTL: &str = "/usr/bin/systemctl";
pub const NOTIFY_SEND: &str = "/usr/bin/notify-send";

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
    output_mit_leser(program, args, timeout, what, |mut out| {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v
    })
}

fn output_mit_leser(
    program: &str,
    args: &[&str],
    timeout: Duration,
    what: &str,
    lesen: impl FnOnce(std::process::ChildStdout) -> Vec<u8> + Send + 'static,
) -> Result<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    quiet_env(&mut cmd);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))?;
    let out = child.stdout.take().expect("stdout ist gepiped");
    let mut err = child.stderr.take().expect("stderr ist gepiped");
    let t_out = thread::spawn(move || lesen(out));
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
    without_deleted(&std::env::current_exe()?)
        .canonicalize()
        .context("Pfad der Programmdatei")
}

/// Wurde die Datei inzwischen ersetzt (Selbst-Update), meldet Linux den alten Pfad mit „ (deleted)“.
/// Dann gilt der Pfad selbst – dort liegt die neue Version.
fn without_deleted(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_suffix(" (deleted)") {
        Some(orig) => PathBuf::from(orig),
        None => path.to_path_buf(),
    }
}

/// Dieses Programm durch die (neue) Datei ersetzen, mit `args` – Sperren gehen dabei frei.
/// Kehrt nur bei einem Fehler zurück.
pub fn restart_self(args: &[&str]) -> anyhow::Error {
    use std::os::unix::process::CommandExt;
    match current_exe() {
        Ok(exe) => anyhow::Error::new(Command::new(exe).args(args).exec()).context("Neustart fehlgeschlagen"),
        Err(e) => e,
    }
}

/// Pfad und Argumente für `pkexec <eigene Datei> …` – nur aus der geschützten Kopie.
fn root_command(args: &[String]) -> Result<Vec<String>> {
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
    let mut a = vec![exe.to_str().context("Pfad ist kein gültiger Text")?.to_string()];
    a.extend(args.iter().cloned());
    Ok(a)
}

/// Zeitlimit für den ganzen Root-Teil (Installationen plus Passwortabfrage).
const ROOT_TIMEOUT: Duration = Duration::from_secs(INSTALL_TIMEOUT.as_secs() + 600);

/// Eigene Datei per `pkexec` mit Rootrechten starten (Passwortabfrage im Terminal). Die Ausgabe wird live gezeigt und zugleich gesammelt (für `update` in der
/// Kommandozeile). Zeilen, die mit `hide` beginnen (die Ergebniszeile), werden nur gesammelt.
pub fn run_as_root_streamed(args: &[String], hide: &str) -> Result<(ExitStatus, String)> {
    use std::io::{BufRead, BufReader, Write};
    let a = root_command(args)?;
    println!("\nFür System-Updates werden Rootrechte gebraucht – bitte das Passwort eingeben.");
    let mut cmd = Command::new(PKEXEC);
    cmd.args(&a).stdin(Stdio::null()).stdout(Stdio::piped());
    quiet_env(&mut cmd);
    let mut child = cmd.spawn().context("pkexec konnte nicht gestartet werden")?;
    let out = child.stdout.take().expect("stdout ist gepiped");
    let hide = hide.to_string();
    let reader = thread::spawn(move || {
        let mut all = String::new();
        let mut console = std::io::stdout();
        for line in BufReader::new(out).lines().map_while(std::result::Result::ok) {
            if !line.starts_with(&hide) {
                let _ = writeln!(console, "{line}");
            }
            all.push_str(&line);
            all.push('\n');
        }
        all
    });
    let status = wait(&mut child, ROOT_TIMEOUT, "pkexec")?;
    Ok((status, reader.join().unwrap_or_default()))
}

/// Wie `run_as_root_streamed`, aber nur mit gesammelter Ausgabe (für Fenster und Tray; die Passwortabfrage
/// zeigt dann das grafische Fenster von polkit).
pub fn run_as_root_captured(args: &[String]) -> Result<Output> {
    let a = root_command(args)?;
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    output(PKEXEC, &a, ROOT_TIMEOUT, "pkexec")
}

/// Beim Selbst-Update nur die Fortschrittsmeldungen des installierten Agenten anzeigen.
pub fn agent_mit_fortschritt(melden: impl Fn(String) + Send + 'static) -> Result<Output> {
    use std::io::{BufRead, BufReader};
    let args = root_command(&["install-verified".into()])?;
    let a: Vec<_> = args.iter().map(String::as_str).collect();
    output_mit_leser(PKEXEC, &a, ROOT_TIMEOUT, "pkexec", move |out| {
        for line in BufReader::new(out).lines().map_while(std::result::Result::ok) {
            if let Some(text) = line.strip_prefix("Update-Agent · ") {
                melden(text.to_owned());
            }
        }
        Vec::new()
    })
}

/// Hat `pkexec` abgebrochen, weil das Passwort nicht eingegeben wurde (126) oder nicht berechtigt (127)?
pub fn root_cancelled(st: &ExitStatus) -> bool {
    matches!(st.code(), Some(126) | Some(127))
}

/// Eigene Datei im Hintergrund starten (eigene Prozessgruppe, ohne Ein- und Ausgabe) –
/// z. B. das Tray-Symbol, wenn das Fenster geschlossen wird.
pub fn spawn_self(args: &[&str]) -> Result<()> {
    use std::os::unix::process::CommandExt;
    Command::new(current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("Update-Agent konnte nicht gestartet werden")?;
    Ok(())
}

/// Ordner für Sperren und den Fenster-Socket: `$XDG_RUNTIME_DIR/update-agent` (nur für diesen
/// Benutzer), sonst `~/.cache/update-agent`.
pub fn runtime_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("update-agent");
    std::fs::create_dir_all(&dir).ok()?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    Some(dir)
}

/// Sperre über `flock` – frei, sobald der Prozess endet (auch bei Absturz). Hält, solange der Wert lebt.
pub struct Lock {
    file: std::fs::File,
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Zwischen fork und exec kann ein Kind noch denselben Dateideskriptor
        // halten. Dann genügt es nicht, nur unsere Kopie zu schließen.
        let _ = self.file.unlock();
    }
}

impl Lock {
    /// Sperre `name` belegen, ohne zu warten. `None`, wenn ein anderer Prozess sie hält.
    pub fn try_acquire(name: &str) -> Option<Lock> {
        let path = runtime_dir()?.join(name);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .ok()?;
        file.try_lock().ok()?;
        Some(Lock { file })
    }

    /// Hält gerade ein anderer Prozess die Sperre?
    pub fn is_held(name: &str) -> bool {
        Self::try_acquire(name).is_none()
    }
}

/// Eintrag aus `/sys/class/power_supply`.
pub struct Supply {
    pub kind: String,
    pub online: bool,
    /// `scope = Device`: Akku eines Geräts (Funkmaus, Tastatur) – nicht der des Rechners.
    pub device: bool,
}

/// Akkubetrieb: nur, wenn der Rechner einen Akku hat und kein Netzteil angeschlossen ist
/// (Desktop-PCs ohne Akku laufen nie „im Akkubetrieb“).
pub fn on_battery_from(supplies: &[Supply]) -> bool {
    let has_battery = supplies.iter().any(|s| s.kind == "Battery" && !s.device);
    let mains_online = supplies.iter().any(|s| s.kind != "Battery" && s.online && !s.device);
    has_battery && !mains_online
}

pub fn on_battery() -> bool {
    let Ok(dir) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    let read = |p: PathBuf| {
        std::fs::read_to_string(p)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let supplies: Vec<Supply> = dir
        .flatten()
        .map(|e| Supply {
            kind: read(e.path().join("type")),
            online: read(e.path().join("online")) == "1",
            device: read(e.path().join("scope")) == "Device",
        })
        .collect();
    on_battery_from(&supplies)
}

/// `struct tm` von glibc (x86_64 und aarch64).
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: i64,
    zone: *const std::ffi::c_char,
}

extern "C" {
    fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
}

/// Uhrzeit in der Zeitzone des Rechners, z. B. `14:03` (für Anzeigen im Fenster).
pub fn local_time_hm() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default();
    let mut tm = Tm {
        sec: 0,
        min: 0,
        hour: 0,
        mday: 0,
        mon: 0,
        year: 0,
        wday: 0,
        yday: 0,
        isdst: 0,
        gmtoff: 0,
        zone: std::ptr::null(),
    };
    if unsafe { localtime_r(&now, &mut tm) }.is_null() {
        return String::new();
    }
    format!("{:02}:{:02}", tm.hour, tm.min)
}

/// Datei oder Webseite mit dem Standardprogramm öffnen (fester Pfad zu xdg-open).
pub fn open(target: &str) {
    const XDG_OPEN: &str = "/usr/bin/xdg-open";
    if available(XDG_OPEN) {
        let _ = Command::new(XDG_OPEN)
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Benachrichtigung über `notify-send` (fehlt es, passiert nichts).
pub fn notify(title: &str, body: &str) {
    if !available(NOTIFY_SEND) {
        return;
    }
    let _ = output(
        NOTIFY_SEND,
        &["--app-name=Update-Agent", "--icon=update-agent", "--", title, body],
        Duration::from_secs(10),
        "notify-send",
    );
}

/// Muss neu gestartet werden? (Ubuntu legt dafür eine Datei an.)
pub fn reboot_required() -> bool {
    Path::new("/var/run/reboot-required").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_exe_uses_original_path() {
        assert_eq!(
            without_deleted(Path::new("/usr/bin/update-agent (deleted)")),
            Path::new("/usr/bin/update-agent")
        );
        assert_eq!(
            without_deleted(Path::new("/usr/bin/update-agent")),
            Path::new("/usr/bin/update-agent")
        );
    }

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
    fn battery_only_without_power_supply() {
        let e = |kind: &str, online: bool, device: bool| Supply {
            kind: kind.into(),
            online,
            device,
        };
        assert!(on_battery_from(&[e("Battery", false, false), e("Mains", false, false)]));
        assert!(!on_battery_from(&[e("Battery", false, false), e("Mains", true, false)]));
        assert!(!on_battery_from(&[e("Battery", false, false), e("USB", true, false)]));
        // Desktop-PC mit Funkmaus: deren Akku zählt nicht
        assert!(!on_battery_from(&[e("Battery", false, true)]));
        assert!(!on_battery_from(&[]));
    }

    #[test]
    fn local_time_looks_like_a_clock() {
        let t = local_time_hm();
        assert_eq!(t.len(), 5, "{t}");
        assert_eq!(&t[2..3], ":");
    }

    #[test]
    fn lock_is_exclusive() {
        let name = format!("test-{}.lock", std::process::id());
        let first = Lock::try_acquire(&name).expect("erste Sperre");
        // flock gilt pro geöffneter Datei: ein zweites Öffnen im selben Prozess bekommt sie nicht.
        assert!(Lock::is_held(&name));
        let kopie = first.file.try_clone().unwrap();
        drop(first);
        assert!(!Lock::is_held(&name));
        drop(kopie);
        if let Some(dir) = runtime_dir() {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    #[test]
    fn runs_with_timeout() {
        let out = output("/bin/sh", &["-c", "echo hallo"], Duration::from_secs(5), "sh").unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hallo");
        let err = output("/bin/sleep", &["5"], Duration::from_millis(300), "sleep").unwrap_err();
        assert!(format!("{err}").contains("Zeitlimit"));
    }
}
