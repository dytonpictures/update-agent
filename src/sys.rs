//! Systemnahe Hilfen für Sicherheit und Stabilität:
//! - feste, vertrauenswürdige Pfade (statt PATH-Suche oder Umgebungsvariablen),
//! - Prozesse mit Zeitlimit,
//! - eine Sperre, damit nie zwei Installationen gleichzeitig laufen.

use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use std::io::Read;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const MINUTE: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// Vertrauenswürdige Pfade
// ---------------------------------------------------------------------------

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const FOLDERID_PROGRAM_DATA: Guid = Guid(
    0x62AB5D82,
    0xFDC1,
    0x4DC3,
    [0xA9, 0xDD, 0x07, 0x0D, 0x1D, 0x49, 0x5D, 0x97],
);
const FOLDERID_LOCAL_APP_DATA: Guid = Guid(
    0xF1B32785,
    0x6FBA,
    0x4FCF,
    [0x9D, 0x55, 0x7B, 0x8E, 0x7F, 0x15, 0x70, 0x91],
);
const FOLDERID_PROGRAM_FILES: Guid = Guid(
    0x905E63B6,
    0xC1BF,
    0x494E,
    [0xB2, 0x9C, 0x65, 0xB7, 0x32, 0xD3, 0xD2, 0x1A],
);

#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: isize, out: *mut *mut u16) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}
#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> isize;
    fn WaitForSingleObject(h: isize, ms: u32) -> u32;
    fn ReleaseMutex(h: isize) -> i32;
    fn CloseHandle(h: isize) -> i32;
}

/// Ordner über die Windows-API (nicht über Umgebungsvariablen, die jeder Benutzer ändern kann).
fn known_folder(id: &Guid) -> Option<PathBuf> {
    unsafe {
        let mut p: *mut u16 = std::ptr::null_mut();
        if SHGetKnownFolderPath(id, 0, 0, &mut p) != 0 || p.is_null() {
            return None;
        }
        let mut len = 0;
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        CoTaskMemFree(p.cast());
        Some(PathBuf::from(s))
    }
}

/// C:\Windows\System32
pub fn system32() -> PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return PathBuf::from(r"C:\Windows\System32");
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

/// Programm aus System32 (powershell, schtasks, reg, shutdown, ...).
pub fn system_tool(rel: &str) -> PathBuf {
    system32().join(rel)
}

pub fn powershell() -> PathBuf {
    system_tool(r"WindowsPowerShell\v1.0\powershell.exe")
}

pub fn program_data() -> PathBuf {
    known_folder(&FOLDERID_PROGRAM_DATA).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

pub fn program_files() -> PathBuf {
    known_folder(&FOLDERID_PROGRAM_FILES).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn local_app_data() -> Option<PathBuf> {
    known_folder(&FOLDERID_LOCAL_APP_DATA)
}

/// Fester Installationsort, den nur Administratoren beschreiben dürfen.
pub fn install_dir() -> PathBuf {
    program_files().join("UpdateAgent")
}

/// Pfad der installierten EXE.
pub fn installed_exe() -> PathBuf {
    install_dir().join("update-agent.exe")
}

/// Läuft gerade die installierte EXE (und nicht z. B. eine heruntergeladene Kopie)?
pub fn running_installed() -> bool {
    std::env::current_exe().is_ok_and(|e| same_path(&e, &installed_exe()))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Liegt die laufende EXE an einem Ort, den nur Administratoren ändern können?
pub fn exe_is_protected(exe: &Path) -> bool {
    let pf = program_files().to_string_lossy().to_lowercase();
    let e = exe.to_string_lossy().to_lowercase();
    e.starts_with(&(pf + "\\"))
}

// ---------------------------------------------------------------------------
// Registry (über reg.exe mit festem Pfad)
// ---------------------------------------------------------------------------

/// Liest einen Zeichenketten-Wert aus der Registry, z. B. `reg_value(r"HKLM\SOFTWARE\...", "Name")`.
pub fn reg_value(key: &str, name: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(system_tool("reg.exe"));
    cmd.args(["query", key, "/v", name])
        .creation_flags(crate::ps::CREATE_NO_WINDOW);
    let out = output(&mut cmd, MINUTE, "reg").ok()?;
    if !out.status.success() {
        return None;
    }
    parse_reg_value(&String::from_utf8_lossy(&out.stdout), name)
}

/// Schreibt einen Zeichenketten-Wert in die Registry (legt den Schlüssel bei Bedarf an).
pub fn reg_set_sz(key: &str, name: &str, value: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(system_tool("reg.exe"));
    cmd.args(["add", key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"])
        .creation_flags(crate::ps::CREATE_NO_WINDOW);
    let out = output(&mut cmd, MINUTE, "reg")?;
    if !out.status.success() {
        bail!("Registry: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Löscht einen Registry-Schlüssel (Fehler, z. B. "nicht vorhanden", werden ignoriert).
pub fn reg_delete_key(key: &str) {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(system_tool("reg.exe"));
    cmd.args(["delete", key, "/f"])
        .creation_flags(crate::ps::CREATE_NO_WINDOW);
    let _ = output(&mut cmd, MINUTE, "reg");
}

/// Zeile aus `reg query`: `    Name    REG_SZ    Wert`
pub fn parse_reg_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(name)?;
        // Der Name muss vollständig passen ("Version" darf nicht "VersionToReport" treffen).
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim_start();
        let value = rest
            .strip_prefix("REG_EXPAND_SZ")
            .or_else(|| rest.strip_prefix("REG_SZ"))?
            .trim();
        // %Variablen% (REG_EXPAND_SZ) nicht auflösen – unsicher und hier unüblich.
        (!value.is_empty() && !value.contains('%')).then(|| value.to_string())
    })
}

// ---------------------------------------------------------------------------
// Prozesse mit Zeitlimit
// ---------------------------------------------------------------------------

fn wait_with_deadline(child: &mut std::process::Child, timeout: Duration, what: &str) -> Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "{what}: Zeitüberschreitung nach {} Minuten – abgebrochen",
                timeout.as_secs() / 60
            );
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Wie `Command::output`, aber mit Zeitlimit. Hängt der Prozess, wird er beendet.
pub fn output(cmd: &mut Command, timeout: Duration, what: &str) -> Result<Output> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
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

    let status = wait_with_deadline(&mut child, timeout, what)?;
    Ok(Output {
        status,
        stdout: t_out.join().unwrap_or_default(),
        stderr: t_err.join().unwrap_or_default(),
    })
}

/// Wie `Command::status` (Ausgabe sichtbar im Terminal), aber mit Zeitlimit.
pub fn status(cmd: &mut Command, timeout: Duration, what: &str) -> Result<ExitStatus> {
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))?;
    wait_with_deadline(&mut child, timeout, what)
}

// ---------------------------------------------------------------------------
// Sperre: immer nur eine Installation gleichzeitig (Fenster, Tray, Terminal, Task)
// ---------------------------------------------------------------------------

/// Gehalten, solange installiert wird. Wird im selben Thread wieder freigegeben (nicht `Send`).
pub struct WorkLock(isize, PhantomData<*const ()>);

impl WorkLock {
    pub fn try_acquire() -> Option<WorkLock> {
        // Tests nutzen eine eigene Sperre: sonst störten sie einen laufenden echten Agenten (und umgekehrt).
        #[cfg(not(test))]
        let name = "Local\\UpdateAgentWork".to_string();
        #[cfg(test)]
        let name = format!("Local\\UpdateAgentWorkTest-{}", std::process::id());
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if h == 0 {
                return None;
            }
            // 0 = erhalten, 0x80 = vom abgestürzten Vorbesitzer übernommen
            match WaitForSingleObject(h, 0) {
                0 | 0x80 => Some(WorkLock(h, PhantomData)),
                _ => {
                    CloseHandle(h);
                    None
                }
            }
        }
    }
}

impl Drop for WorkLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

// ---------------------------------------------------------------------------
// Ortszeit direkt von Windows (ersetzt chrono – nur für Zeitstempel in Log und Verlauf)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(t: *mut SystemTime);
}

/// Ortszeit (Datum und Uhrzeit, sekundengenau).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl LocalTime {
    /// `2026-12-07 03:04:05` (Log)
    pub fn stamp(&self) -> String {
        format!("{:04}-{:02}-{:02} {}", self.year, self.month, self.day, self.hms())
    }

    /// `03:04:05` (Verlauf)
    pub fn hms(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// `03:04` ("zuletzt gesucht")
    pub fn hm(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// Aktuelle Ortszeit laut Windows.
pub fn local_now() -> LocalTime {
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    LocalTime {
        year: t.year,
        month: t.month,
        day: t.day,
        hour: t.hour,
        minute: t.minute,
        second: t.second,
    }
}

pub const BUSY_ELSEWHERE: &str =
    "Es läuft bereits eine Installation (anderes Fenster, Terminal oder geplanter Task) – bitte später erneut versuchen.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_local_time_with_leading_zeros() {
        let t = LocalTime {
            year: 2026,
            month: 12,
            day: 7,
            hour: 3,
            minute: 4,
            second: 5,
        };
        assert_eq!(t.stamp(), "2026-12-07 03:04:05");
        assert_eq!(t.hms(), "03:04:05");
        assert_eq!(t.hm(), "03:04");
    }

    #[test]
    fn reads_plausible_local_time_from_windows() {
        let t = local_now();
        assert!(t.year >= 2024 && (1..=12).contains(&t.month) && (1..=31).contains(&t.day));
        assert!(t.hour < 24 && t.minute < 60 && t.second < 61);
    }
}
