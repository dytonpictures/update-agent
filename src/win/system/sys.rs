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
    fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

/// Eine https-Adresse im Standardbrowser öffnen (über die Shell, kein Programm über PATH).
pub fn open_url(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        anyhow::bail!("Nur https-Adressen");
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let (verb, file) = (wide("open"), wide(url));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        mask: 0,
        hwnd: 0,
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: std::ptr::null(),
        directory: std::ptr::null(),
        show: 1, // SW_SHOWNORMAL
        inst_app: 0,
        id_list: std::ptr::null_mut(),
        class: std::ptr::null(),
        hkey_class: 0,
        hot_key: 0,
        icon_or_monitor: 0,
        process: 0,
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        anyhow::bail!("Browser konnte nicht geöffnet werden");
    }
    Ok(())
}

/// Läuft der PC gerade über den Akku (oder ist der Energiesparmodus an)? Unbekannt = nein.
pub fn on_battery() -> bool {
    let mut st = PowerStatus::default();
    if unsafe { GetSystemPowerStatus(&mut st) } == 0 {
        return false;
    }
    // ACLineStatus: 0 = Akku, 1 = Netzteil, 255 = unbekannt; SystemStatusFlag 1 = Energiesparmodus.
    st.ac_line_status == 0 || st.system_status_flag == 1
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

/// Erste Verknüpfung (Junction, Symlink, Bereitstellungspunkt) auf dem Weg zu `path`, die Datei selbst
/// eingeschlossen; `None`, wenn es keine gibt. Noch nicht vorhandene Teile zählen nicht.
/// Für Schreibzugriffe mit Adminrechten in Ordner des Benutzers: Über eine Verknüpfung ließe sich
/// sonst eine beliebige Datei (z. B. in System32) anlegen oder verändern.
pub fn link_on_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    path.ancestors()
        .take_while(|p| p.parent().is_some()) // das Laufwerk selbst nicht
        .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0))
        .map(Path::to_path_buf)
}

/// Darf dieser Prozess hier schreiben? Ohne Adminrechte immer (Windows prüft die Rechte selbst);
/// mit Adminrechten nur, wenn keine Verknüpfung auf dem Weg liegt.
pub fn safe_to_write(path: &Path) -> bool {
    !is_admin() || link_on_path(path).is_none()
}

/// Liegt die laufende EXE an einem Ort, den nur Administratoren ändern können?
pub fn exe_is_protected(exe: &Path) -> bool {
    // Unter Daten liegen benutzerbeschreibbare Dateien. Nur die installierte EXE
    // selbst darf mit erhöhten Rechten als geplante Aufgabe starten.
    same_path(exe, &installed_exe()) && link_on_path(exe).is_none()
}

// ---------------------------------------------------------------------------
// Registry (über reg.exe mit festem Pfad)
// ---------------------------------------------------------------------------

/// Liest einen Zeichenketten-Wert aus der Registry, z. B. `reg_value(r"HKLM\SOFTWARE\...", "Name")`.
pub fn reg_value(key: &str, name: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(system_tool("reg.exe"));
    cmd.args(["query", key, "/v", name])
        .creation_flags(crate::win::system::ps::CREATE_NO_WINDOW);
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
        .creation_flags(crate::win::system::ps::CREATE_NO_WINDOW);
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
        .creation_flags(crate::win::system::ps::CREATE_NO_WINDOW);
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
// Rechte, Registry-Prüfung und UAC-Start direkt über Win32 (ohne PowerShell)
// ---------------------------------------------------------------------------

#[link(name = "advapi32")]
extern "system" {
    fn AllocateAndInitializeSid(
        authority: *const [u8; 6],
        count: u8,
        a0: u32,
        a1: u32,
        a2: u32,
        a3: u32,
        a4: u32,
        a5: u32,
        a6: u32,
        a7: u32,
        sid: *mut *mut c_void,
    ) -> i32;
    fn CheckTokenMembership(token: isize, sid: *mut c_void, is_member: *mut i32) -> i32;
    fn FreeSid(sid: *mut c_void) -> *mut c_void;
    fn RegOpenKeyExW(key: isize, sub_key: *const u16, options: u32, sam: u32, out: *mut isize) -> i32;
    fn RegCloseKey(key: isize) -> i32;
    fn RegEnumKeyExW(
        key: isize,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_len: *mut u32,
        last_write: *mut u64,
    ) -> i32;
    fn RegGetValueW(
        key: isize,
        sub_key: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        len: *mut u32,
    ) -> i32;
}

/// Text-Wert unter `HKEY_LOCAL_MACHINE` (64-Bit-Ansicht), z. B. die Windows-Version.
pub fn hklm_string(sub_key: &str, value: &str) -> Option<String> {
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x2;
    const RRF_SUBKEY_WOW6464KEY: u32 = 0x1_0000;
    let key: Vec<u16> = sub_key.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return None;
    }
    let n = (len as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
}

/// Windows-Version für Fehlerberichte, z. B. „Windows 11 Pro 24H2 (Build 26100)“.
pub fn windows_version() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let get = |v| hklm_string(KEY, v).unwrap_or_default();
    windows_version_text(&get("ProductName"), &get("DisplayVersion"), &get("CurrentBuild"))
}

/// Windows 11 meldet in `ProductName` noch „Windows 10“ – an der Build-Nummer erkennen.
pub fn windows_version_text(product: &str, display: &str, build: &str) -> String {
    let mut product = product.to_string();
    if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        product = product.replace("Windows 10", "Windows 11");
    }
    let mut s = if product.is_empty() {
        "Windows".to_string()
    } else {
        product
    };
    if !display.is_empty() {
        s.push(' ');
        s.push_str(display);
    }
    if !build.is_empty() {
        s.push_str(&format!(" (Build {build})"));
    }
    s
}

/// Läuft der Prozess mit Administratorrechten (Mitglied der Administratoren mit aktivem Token)?
/// Wie `WindowsPrincipal.IsInRole(Administrator)`: ein durch UAC eingeschränktes Token zählt nicht.
pub fn is_admin() -> bool {
    const SECURITY_NT_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 5];
    const SECURITY_BUILTIN_DOMAIN_RID: u32 = 0x20;
    const DOMAIN_ALIAS_RID_ADMINS: u32 = 0x220;
    unsafe {
        let mut sid: *mut c_void = std::ptr::null_mut();
        if AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            SECURITY_BUILTIN_DOMAIN_RID,
            DOMAIN_ALIAS_RID_ADMINS,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        ) == 0
        {
            return false;
        }
        let mut member = 0i32;
        let ok = CheckTokenMembership(0, sid, &mut member) != 0;
        FreeSid(sid);
        ok && member != 0
    }
}

/// Gibt es den Schlüssel unter `HKEY_LOCAL_MACHINE` (64-Bit-Ansicht)?
pub fn hklm_key_exists(sub_key: &str) -> bool {
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const KEY_READ: u32 = 0x2_0019;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    let name: Vec<u16> = sub_key.encode_utf16().chain(Some(0)).collect();
    let mut key = 0isize;
    unsafe {
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            name.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        ) != 0
        {
            return false;
        }
        RegCloseKey(key);
    }
    true
}

/// Namen der Unterschlüssel unter `HKEY_LOCAL_MACHINE` (64-Bit-Ansicht); leer, wenn es ihn nicht gibt.
pub fn hklm_subkeys(sub_key: &str) -> Vec<String> {
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const KEY_READ: u32 = 0x2_0019;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    let name: Vec<u16> = sub_key.encode_utf16().chain(Some(0)).collect();
    let mut key = 0isize;
    let mut names = Vec::new();
    unsafe {
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            name.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        ) != 0
        {
            return names;
        }
        // Schlüsselnamen sind höchstens 255 Zeichen lang.
        let mut buf = [0u16; 256];
        for index in 0.. {
            let mut len = buf.len() as u32;
            let rc = RegEnumKeyExW(
                key,
                index,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            // 0 = weiterer Eintrag; ERROR_NO_MORE_ITEMS (259) oder ein Fehler beendet die Liste.
            if rc != 0 {
                break;
            }
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        RegCloseKey(key);
    }
    names
}

#[repr(C)]
struct ShellExecuteInfoW {
    cb_size: u32,
    mask: u32,
    hwnd: isize,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    inst_app: isize,
    id_list: *mut c_void,
    class: *const u16,
    hkey_class: isize,
    hot_key: u32,
    icon_or_monitor: isize,
    process: isize,
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *const c_void, flags: u32) -> i32;
    fn CoUninitialize();
}
#[link(name = "kernel32")]
extern "system" {
    fn GetExitCodeProcess(h: isize, code: *mut u32) -> i32;
}

/// Die UAC-Abfrage wurde abgebrochen (`ERROR_CANCELLED`).
pub const UAC_CANCELLED: &str = "Abgebrochen – die Windows-Abfrage nach Administratorrechten wurde abgelehnt";

/// Höchstdauer, die auf einen Prozess mit Adminrechten gewartet wird. Der Admin-Teil begrenzt jeden
/// Schritt selbst (Windows Update bis 4 h, je Chocolatey-Paket 60 min) – das hier ist nur die Notbremse.
pub const ELEVATED_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

/// Startet `exe` mit Adminrechten (UAC-Abfrage, Verb `runas`) und wartet auf das Ende.
/// Gibt den Exit-Code zurück; bricht der Nutzer die Abfrage ab, ist der Fehler [`UAC_CANCELLED`].
pub fn run_as_admin(exe: &Path, args: &[String]) -> Result<i32> {
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
    const SEE_MASK_NOASYNC: u32 = 0x100;
    const SW_HIDE: i32 = 0;
    const ERROR_CANCELLED: i32 = 1223;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const WAIT_OBJECT_0: u32 = 0;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let verb = wide("runas");
    let file = wide(&exe.display().to_string());
    crate::win::agent::debug::trace(|| format!("UAC-Start: {} {}", exe.display(), command_line(args)));
    let params = wide(&command_line(args));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: 0,
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: params.as_ptr(),
        directory: std::ptr::null(),
        show: SW_HIDE,
        inst_app: 0,
        id_list: std::ptr::null_mut(),
        class: std::ptr::null(),
        hkey_class: 0,
        hot_key: 0,
        icon_or_monitor: 0,
        process: 0,
    };
    unsafe {
        // ShellExecuteEx kann Shell-Erweiterungen über COM laden – Thread dafür vorbereiten.
        let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let ok = ShellExecuteExW(&mut info) != 0;
        let err = std::io::Error::last_os_error();
        if com >= 0 {
            CoUninitialize();
        }
        if !ok {
            if err.raw_os_error() == Some(ERROR_CANCELLED) {
                bail!(UAC_CANCELLED);
            }
            bail!("Start mit Administratorrechten fehlgeschlagen: {err}");
        }
        if info.process == 0 {
            bail!("Start mit Administratorrechten fehlgeschlagen");
        }
        let ms = u32::try_from(ELEVATED_TIMEOUT.as_millis()).unwrap_or(u32::MAX - 1);
        let waited = WaitForSingleObject(info.process, ms);
        let mut code = 0u32;
        let got = waited == WAIT_OBJECT_0 && GetExitCodeProcess(info.process, &mut code) != 0;
        CloseHandle(info.process);
        if !got {
            bail!("Läuft nach 12 Stunden immer noch – Ergebnis unbekannt");
        }
        Ok(code as i32)
    }
}

/// Baut eine Kommandozeile so, dass Windows (`CommandLineToArgvW`, Rust `std::env::args`)
/// genau diese Argumente wieder herausliest – auch mit Leerzeichen, `"` und `\` am Ende.
pub fn command_line(args: &[String]) -> String {
    args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ")
}

fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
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
    let started = std::time::Instant::now();
    crate::win::agent::debug::trace(|| {
        format!(
            "Start {what} (Limit {} s): {}",
            timeout.as_secs(),
            crate::win::agent::debug::command_text(cmd)
        )
    });
    let result = output_inner(cmd, timeout, what, None);
    crate::win::agent::debug::trace(|| match &result {
        Ok(o) => format!(
            "Ende {what} nach {} ms: {} – stdout {} Bytes, stderr {} Bytes\n  stdout: {}\n  stderr: {}",
            started.elapsed().as_millis(),
            o.status,
            o.stdout.len(),
            o.stderr.len(),
            crate::win::agent::debug::clip(&String::from_utf8_lossy(&o.stdout), 1500),
            crate::win::agent::debug::clip(&String::from_utf8_lossy(&o.stderr), 800),
        ),
        Err(e) => format!("Fehler {what} nach {} ms: {e:#}", started.elapsed().as_millis()),
    });
    result
}

/// Vertrauliche Eingabe nie in die Argumentliste oder den Debug-Trace übernehmen.
pub fn mit_eingabe(cmd: &mut Command, daten: Vec<u8>, timeout: Duration, what: &str) -> Result<Output> {
    output_inner(cmd, timeout, what, Some(daten))
}

fn output_inner(cmd: &mut Command, timeout: Duration, what: &str, daten: Option<Vec<u8>>) -> Result<Output> {
    cmd.stdin(if daten.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))?;

    let schreiber = daten.map(|bytes| {
        use std::io::Write;
        let mut eingabe = child.stdin.take().expect("stdin ist gepiped");
        thread::spawn(move || eingabe.write_all(&bytes))
    });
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
    if let Some(t) = schreiber {
        t.join().map_err(|_| anyhow::anyhow!("Eingabe abgebrochen"))??;
    }
    Ok(Output {
        status,
        stdout: t_out.join().unwrap_or_default(),
        stderr: t_err.join().unwrap_or_default(),
    })
}

/// Wie `Command::status` (Ausgabe sichtbar im Terminal), aber mit Zeitlimit.
pub fn status(cmd: &mut Command, timeout: Duration, what: &str) -> Result<ExitStatus> {
    let started = std::time::Instant::now();
    crate::win::agent::debug::trace(|| {
        format!(
            "Start {what} (Limit {} s): {}",
            timeout.as_secs(),
            crate::win::agent::debug::command_text(cmd)
        )
    });
    let result = cmd
        .spawn()
        .with_context(|| format!("{what} konnte nicht gestartet werden"))
        .and_then(|mut child| wait_with_deadline(&mut child, timeout, what));
    crate::win::agent::debug::trace(|| match &result {
        Ok(st) => format!("Ende {what} nach {} ms: {st}", started.elapsed().as_millis()),
        Err(e) => format!("Fehler {what} nach {} ms: {e:#}", started.elapsed().as_millis()),
    });
    result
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
    "Es läuft schon eine Installation (anderes Fenster, Kommandozeile oder automatische Updates) – bitte später erneut versuchen.";

pub fn akkustand() -> Option<u8> {
    let mut st = PowerStatus::default();
    (unsafe { GetSystemPowerStatus(&mut st) } != 0 && st.battery_life_percent <= 100).then_some(st.battery_life_percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_junction_on_the_way_to_a_file() {
        let base = std::env::temp_dir().join(format!("update-agent-test-link-{}", std::process::id()));
        let (real, link) = (base.join("real"), base.join("update-agent"));
        std::fs::create_dir_all(&real).unwrap();
        let ok = Command::new(system_tool("cmd.exe"))
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "Junction konnte nicht angelegt werden");
        // So würde ein Angreifer den Log-Ordner umbiegen.
        assert_eq!(link_on_path(&link.join("update-agent.log")), Some(link.clone()));
        assert_eq!(link_on_path(&real.join("update-agent.log")), None);
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn names_windows_version() {
        assert_eq!(
            windows_version_text("Windows 10 Pro", "24H2", "26100"),
            "Windows 11 Pro 24H2 (Build 26100)"
        );
        assert_eq!(
            windows_version_text("Windows 10 Home", "22H2", "19045"),
            "Windows 10 Home 22H2 (Build 19045)"
        );
        assert_eq!(windows_version_text("", "", ""), "Windows");
    }

    #[test]
    fn command_line_quotes_like_windows_expects() {
        let a = |v: &[&str]| command_line(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(a(&["install-self", "--autostart"]), "install-self --autostart");
        assert_eq!(
            a(&["--from", r"C:\Users\Max Muster\a.exe"]),
            r#"--from "C:\Users\Max Muster\a.exe""#
        );
        assert_eq!(a(&[""]), r#""""#);
        // Backslash am Ende vor dem schließenden Anführungszeichen verdoppeln.
        assert_eq!(a(&[r"C:\Mit Leer\"]), r#""C:\Mit Leer\\""#);
        // Anführungszeichen im Wert maskieren (samt vorangehender Backslashes).
        assert_eq!(a(&[r#"a"b"#]), r#""a\"b""#);
        assert_eq!(a(&[r#"a\"b"#]), r#""a\\\"b""#);
        // Backslashes ohne folgendes Anführungszeichen bleiben, wie sie sind.
        assert_eq!(a(&[r"C:\a\b"]), r"C:\a\b");
    }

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
