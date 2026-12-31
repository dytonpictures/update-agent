//! Selbst-Update nach dem OTA-Prinzip: signiertes Manifest aus dem öffentlichen Release.
//!
//! Die CI legt zu jedem Release `manifest.json` (Version, Dateien je Prozessor-Architektur mit SHA256 und
//! Größe, Notizen) und `manifest.sig` (Ed25519 über die exakten Bytes des Manifests) ab. Der öffentliche
//! Schlüssel steckt in der EXE (`update-signing-key.pub`). Installiert wird nur, was signiert, unverändert
//! und neuer ist – egal über welchen Weg (Proxy, Umleitung) die Dateien kamen.
//!
//! Geladen wird mit `curl.exe` aus System32 bzw. `/usr/bin/curl` (fester Pfad, `-q`: keine `.curlrc` aus dem
//! Benutzerprofil, nur HTTPS – auch bei Weiterleitungen).
//!
//! Linux hat ein eigenes Manifest (`manifest-linux.json` / `.sig`, Produkt `update-agent-linux`) mit demselben
//! Schlüssel und denselben Regeln. Getrennt, weil ältere Windows-Agenten ein Manifest mit unbekannten Dateien
//! ablehnen – ein gemeinsames Manifest würde ihr Selbst-Update stoppen.

use crate::kern::kanal::Kanal;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

/// Hier liegen Releases, Manifest und Signatur (öffentlich).
pub const RELEASES_REPO: &str = "dytonpictures/update-agent";
pub const PRODUCT: &str = "update-agent";
pub const PRODUCT_LINUX: &str = "update-agent-linux";
/// Architekturen des Linux-Pakets (Namen wie bei dpkg).
pub const LINUX_ARCHS: [&str; 2] = ["amd64", "arm64"];

/// Für welches System ein Manifest gilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn product(self) -> &'static str {
        match self {
            Platform::Windows => PRODUCT,
            Platform::Linux => PRODUCT_LINUX,
        }
    }

    pub fn manifest_name(self) -> &'static str {
        match self {
            Platform::Windows => "manifest.json",
            Platform::Linux => "manifest-linux.json",
        }
    }

    pub fn sig_name(self) -> &'static str {
        match self {
            Platform::Windows => "manifest.sig",
            Platform::Linux => "manifest-linux.sig",
        }
    }
}

/// Dateiname des Linux-Pakets einer Version und Architektur (so baut es `packaging/linux/build-deb.sh`).
pub fn deb_name(version: &str, arch: &str) -> String {
    format!("update-agent_{version}_{arch}.deb")
}

/// Zerlegt `Architektur=Pfad` (Kommandozeile von `make-manifest`); `option` steht in der Fehlermeldung.
pub fn split_spec<'a>(spec: &'a str, option: &str) -> Result<(&'a str, &'a str)> {
    spec.split_once('=')
        .with_context(|| format!("{option} erwartet Architektur=Pfad, nicht '{spec}'"))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // nur das Linux-Selbst-Update nutzt es
/// dpkg-Architektur zum Namen, den der Kernel meldet (`uname -m`); `None`: dafür gibt es kein Paket.
pub fn linux_arch(machine: &str) -> Option<&'static str> {
    match machine {
        "x86_64" => Some("amd64"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}
/// Erlaubte Paare aus Prozessor-Architektur und Dateiname – nichts anderes wird geladen.
pub const FILES: [(&str, &str); 2] = [("x64", "update-agent.exe"), ("arm64", "update-agent-arm64.exe")];
/// Obergrenze für Manifest und Signatur.
pub const SMALL_MAX: u64 = 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
pub const NOT_CONFIGURED: &str = "Agent-Updates sind in diesem Build nicht eingerichtet.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub arch: String,
    pub file: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    pub notes: String,
    /// Signierter Prozentsatz der freigeschalteten Rechner. Alte Manifeste gelten für alle.
    #[serde(default = "alle", skip_serializing_if = "vollstaendig")]
    pub rollout: u8,
    pub files: Vec<FileEntry>,
}

// ---------------------------------------------------------------------------
// Frühe Builds haben eine eigene signierte Produktkennung. Auch ältere
// Agenten lehnen sie dadurch ab, selbst wenn GitHub sie als Latest markiert.
const EARLY: &str = "-early";

fn produkt(platform: Platform, early: bool) -> String {
    format!("{}{}", platform.product(), if early { EARLY } else { "" })
}

fn alle() -> u8 {
    100
}

fn vollstaendig(anteil: &u8) -> bool {
    *anteil == 100
}

/// Vor dem Signieren in der Release-CLI.
#[cfg(any(test, windows))]
pub fn mit_rollout(json: &[u8], prozent: u8) -> Result<Vec<u8>> {
    if prozent > 100 {
        bail!("Die Verteilung muss zwischen 0 und 100 Prozent liegen.");
    }
    let mut m: Manifest = serde_json::from_slice(json)?;
    m.rollout = prozent;
    Ok(serde_json::to_vec(&m)?)
}

/// Rechnerkennung nur lokal verwenden. Beim Erhöhen des Anteils bleiben bereits
/// freigeschaltete Rechner in der Gruppe. Ohne Kennung nur vollständige Freigaben.
fn in_gruppe(prozent: u8, kennung: Option<&str>, version: &str) -> bool {
    if prozent == 100 {
        return true;
    }
    let Some(id) = kennung.map(str::trim).filter(|id| !id.is_empty()) else {
        return false;
    };
    let hash = Sha256::digest(format!("update-agent/{version}/{id}"));
    let wert = u16::from_be_bytes([hash[0], hash[1]]);
    u32::from(wert) * 100 < u32::from(prozent) * 65_536
}

/// Direkt lesen, damit die Kennung auch im Debug-Build nicht ins Prozessprotokoll gelangt.
#[cfg(windows)]
fn rechnerkennung() -> Option<String> {
    crate::win::system::sys::hklm_string(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")
}

impl Manifest {
    pub fn freigegeben(&self) -> bool {
        if self.rollout == 100 || self.rollout == 0 {
            return self.rollout == 100;
        }
        #[cfg(windows)]
        let kennung = rechnerkennung();
        #[cfg(target_os = "linux")]
        let kennung = std::fs::read_to_string("/etc/machine-id").ok();
        in_gruppe(self.rollout, kennung.as_deref(), &self.release_tag())
    }

    pub fn release_tag(&self) -> String {
        if self.product.ends_with(EARLY) {
            format!("{}{EARLY}", self.version)
        } else {
            self.version.clone()
        }
    }
}

// Schlüssel und Signatur
// ---------------------------------------------------------------------------

/// Eingebauter öffentlicher Schlüssel; `None`, wenn dieser Build nicht eingerichtet ist.
pub fn public_key() -> Option<[u8; 32]> {
    parse_public_key(include_str!("../../update-signing-key.pub"))
}

fn parse_public_key(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    decode_key(text).ok()
}

/// Base64 (Leerraum am Rand egal) → genau 32 Byte.
pub fn decode_key(b64: &str) -> Result<[u8; 32]> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .context("Schlüssel ist kein gültiges Base64")?;
    bytes
        .try_into()
        .map_err(|b: Vec<u8>| anyhow!("Schlüssel muss 32 Byte lang sein, hat {}", b.len()))
}

pub fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(windows)]
pub fn new_seed() -> Result<[u8; 32]> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow!("Zufallszahlen nicht verfügbar: {e}"))?;
    Ok(seed)
}

pub fn public_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// Signatur (Base64) über genau diese Bytes.
pub fn sign(json: &[u8], seed: &[u8; 32]) -> String {
    encode(&SigningKey::from_bytes(seed).sign(json).to_bytes())
}

/// Prüft Signatur und Inhalt des Windows-Manifests (Kurzform für die Tests).
#[cfg(test)]
pub fn verify_manifest(json: &[u8], sig: &str, key: &[u8; 32]) -> Result<Manifest> {
    verify_for(Platform::Windows, json, sig, key)
}

/// Prüft Signatur und Inhalt eines Manifests für `platform`. Erst danach wird das JSON überhaupt gelesen.
#[cfg(test)]
pub fn verify_for(platform: Platform, json: &[u8], sig: &str, key: &[u8; 32]) -> Result<Manifest> {
    verify_release(platform, false, json, sig, key)
}

pub fn signatur_pruefen(json: &[u8], sig: &str, key: &[u8; 32]) -> Result<()> {
    let invalid = || anyhow!("Signatur ungültig");
    let sig_bytes: [u8; 64] = base64::engine::general_purpose::STANDARD
        .decode(sig.trim())
        .map_err(|_| invalid())?
        .try_into()
        .map_err(|_| invalid())?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| invalid())?;
    key.verify(json, &Signature::from_bytes(&sig_bytes))
        .map_err(|_| invalid())
}

pub fn verify_release(platform: Platform, early: bool, json: &[u8], sig: &str, key: &[u8; 32]) -> Result<Manifest> {
    signatur_pruefen(json, sig, key)?;
    let m: Manifest = serde_json::from_slice(json).context("Manifest unlesbar")?;
    if m.product != produkt(platform, early) {
        bail!("Manifest gehört nicht zum Update-Agent für dieses System");
    }
    if !release_version(&m.version) {
        bail!("Version im Manifest ungültig");
    }
    if m.rollout > 100 {
        bail!("Ungültiger Prozentsatz im Manifest");
    }
    if m.files.is_empty() {
        bail!("Manifest nennt keine Dateien");
    }
    for (index, f) in m.files.iter().enumerate() {
        if f.size == 0 || m.files[..index].iter().any(|other| other.arch == f.arch) {
            bail!("Leere Datei oder doppelte Architektur im Manifest");
        }
        let known = match platform {
            Platform::Windows => FILES.iter().any(|(a, n)| *a == f.arch && *n == f.file),
            Platform::Linux => LINUX_ARCHS.contains(&f.arch.as_str()) && f.file == deb_name(&m.version, &f.arch),
        };
        if !known {
            bail!("Manifest nennt eine unbekannte Datei ({} / {})", f.arch, f.file);
        }
        if f.sha256.len() != 64
            || !f
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            bail!("Prüfsumme im Manifest ungültig");
        }
    }
    Ok(m)
}

/// Manifest für ein Release (UTF-8 ohne BOM, kompakt) – genau diese Bytes werden signiert.
pub fn make_manifest(version: &str, exes: &[(&str, &[u8])], notes: &str) -> Result<Vec<u8>> {
    let early = version.ends_with(EARLY);
    let version = version.strip_suffix(EARLY).unwrap_or(version);
    let mut files = Vec::new();
    for (arch, bytes) in exes {
        let (_, file) = FILES
            .iter()
            .find(|(a, _)| a == arch)
            .with_context(|| format!("Unbekannte Architektur '{arch}' (erlaubt: x64, arm64)"))?;
        files.push(FileEntry {
            arch: arch.to_string(),
            file: file.to_string(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
        });
    }
    let m = Manifest {
        product: produkt(Platform::Windows, early),
        version: version.trim().trim_start_matches(['v', 'V']).into(),
        rollout: 100,
        notes: notes.replace("\r\n", "\n").trim().into(),
        files,
    };
    Ok(serde_json::to_vec(&m)?)
}

/// Manifest für die Linux-Pakete eines Releases: je Architektur `(amd64 | arm64, Inhalt der .deb)`.
pub fn make_linux_manifest(version: &str, debs: &[(&str, &[u8])], notes: &str) -> Result<Vec<u8>> {
    let early = version.ends_with(EARLY);
    let version = version.strip_suffix(EARLY).unwrap_or(version);
    let version = version.trim().trim_start_matches(['v', 'V']).to_string();
    if debs.is_empty() {
        bail!("Kein Linux-Paket angegeben");
    }
    let mut files = Vec::new();
    for (arch, bytes) in debs {
        if !LINUX_ARCHS.contains(arch) {
            bail!("Unbekannte Architektur '{arch}' (erlaubt: amd64, arm64)");
        }
        files.push(FileEntry {
            arch: arch.to_string(),
            file: deb_name(&version, arch),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
        });
    }
    let m = Manifest {
        product: produkt(Platform::Linux, early),
        version,
        rollout: 100,
        notes: notes.replace("\r\n", "\n").trim().into(),
        files,
    };
    Ok(serde_json::to_vec(&m)?)
}

// ---------------------------------------------------------------------------
// Architektur und Prüfsummen
// ---------------------------------------------------------------------------

/// `IMAGE_FILE_MACHINE_*` → Name im Manifest.
pub fn arch_name(machine: u16) -> Option<&'static str> {
    match machine {
        0x8664 => Some("x64"),
        0xAA64 => Some("arm64"),
        _ => None,
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn IsWow64Process2(process: isize, process_machine: *mut u16, native_machine: *mut u16) -> i32;
    fn GetCurrentProcess() -> isize;
}

#[cfg(windows)]
/// Architektur des PCs (nicht des laufenden Programms – eine emulierte x64-EXE auf ARM64 meldet arm64).
pub fn native_arch() -> &'static str {
    let (mut process, mut native) = (0u16, 0u16);
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) } != 0;
    ok.then(|| arch_name(native)).flatten().unwrap_or("x64")
}

/// Passende Datei: gleiche Architektur, auf ARM64 notfalls x64 (läuft emuliert).
pub fn pick_file<'a>(m: &'a Manifest, native: &str) -> Option<&'a FileEntry> {
    let by = |arch: &str| m.files.iter().find(|f| f.arch == arch);
    by(native).or_else(|| if native == "arm64" { by("x64") } else { None })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// SHA256 einer Datei, ohne sie ganz in den Speicher zu laden.
pub fn file_sha256(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).with_context(|| format!("{} nicht lesbar", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Laden
// ---------------------------------------------------------------------------

pub fn latest_url(name: &str) -> String {
    format!("https://github.com/{RELEASES_REPO}/releases/latest/download/{name}")
}

pub fn version_url(version: &str, name: &str) -> String {
    format!("https://github.com/{RELEASES_REPO}/releases/download/v{version}/{name}")
}

/// Argumente für curl: `-q` muss das erste sein (sonst liest curl doch eine `.curlrc`).
fn curl_args(url: &str, max_bytes: u64, out: Option<&Path>) -> Vec<String> {
    let mut a: Vec<String> = [
        "-q",
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-filesize",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(max_bytes.to_string());
    if let Some(out) = out {
        a.push("--output".into());
        a.push(out.display().to_string());
    }
    a.push(url.into());
    a
}

#[cfg(windows)]
fn run_curl(args: &[String], timeout: Duration) -> Result<std::process::Output> {
    use crate::win::system::sys;
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(sys::system_tool("curl.exe"));
    cmd.args(args).creation_flags(crate::win::system::ps::CREATE_NO_WINDOW);
    sys::output(&mut cmd, timeout, "curl")
}

#[cfg(target_os = "linux")]
fn run_curl(args: &[String], timeout: Duration) -> Result<std::process::Output> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    crate::linux::system::proc::output(crate::linux::system::proc::CURL, &args, timeout, "curl")
}

fn curl(args: &[String], timeout: Duration) -> Result<std::process::Output> {
    let out = run_curl(args, timeout)?;
    if !out.status.success() {
        bail!(
            "Download fehlgeschlagen: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

/// Kleine Datei (Manifest, Signatur) direkt in den Speicher.
pub fn fetch(url: &str, max_bytes: u64) -> Result<Vec<u8>> {
    Ok(curl(&curl_args(url, max_bytes, None), FETCH_TIMEOUT)?.stdout)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fortschritt {
    pub geladen: u64,
    pub gesamt: u64,
    pub bytes_pro_sekunde: u64,
    pub versuch: u32,
}

fn fortschritt(gesamt: u64, geladen: u64, start: u64, dauer: Duration, versuch: u32) -> Fortschritt {
    let sekunden = dauer.as_secs_f64().max(0.001);
    Fortschritt {
        geladen: geladen.min(gesamt),
        gesamt,
        bytes_pro_sekunde: (geladen.saturating_sub(start) as f64 / sekunden) as u64,
        versuch,
    }
}

/// Nur einen Teil aus diesem Lauf fortsetzen. Beim letzten Versuch komplett
/// neu laden, etwa wenn der Server keine Bereichsanfragen unterstützt.
fn fortsetzen(versuch: u32, vorhanden: u64, gesamt: u64) -> bool {
    versuch == 2 && vorhanden > 0 && vorhanden < gesamt
}

fn laden(url: &str, groesse: u64, ziel: &Path, mut melden: impl FnMut(Fortschritt)) -> Result<()> {
    let beginn = Instant::now();
    let stand = || std::fs::metadata(ziel).map_or(0, |m| m.len());
    for versuch in 1..=3 {
        let limit = DOWNLOAD_TIMEOUT
            .checked_sub(beginn.elapsed())
            .context("Zeitlimit beim Laden erreicht")?;
        let mut args = curl_args(url, groesse, Some(ziel));
        let mut start = stand();
        if fortsetzen(versuch, start, groesse) {
            args.splice(1..1, ["--continue-at".into(), "-".into()]);
        } else {
            start = 0;
            match std::fs::remove_file(ziel) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let zeit = Instant::now();
        let ergebnis = std::thread::scope(|scope| {
            let abruf = scope.spawn(|| curl(&args, limit));
            while !abruf.is_finished() {
                melden(fortschritt(groesse, stand(), start, zeit.elapsed(), versuch));
                std::thread::sleep(Duration::from_millis(250));
            }
            abruf.join().map_err(|_| anyhow!("Download abgebrochen"))?
        });
        melden(fortschritt(groesse, stand(), start, zeit.elapsed(), versuch));
        match ergebnis {
            Ok(_) => return Ok(()),
            Err(e) if versuch == 3 => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
    unreachable!()
}

/// Eine vollständige Datei erst nach der Prüfung aller Bytes freigeben.
pub fn paket_laden(m: &Manifest, entry: &FileEntry, ziel: &Path, melden: impl FnMut(Fortschritt)) -> Result<()> {
    let url = version_url(&m.release_tag(), &entry.file);
    laden(&url, entry.size, ziel, melden)?;
    check_file(ziel, entry)
}

fn fetch_verified(platform: Platform, early: bool, manifest_url: &str, sig_url: &str) -> Result<Manifest> {
    let key = public_key().context(NOT_CONFIGURED)?;
    let json = fetch(manifest_url, SMALL_MAX)?;
    let sig = fetch(sig_url, SMALL_MAX)?;
    verify_release(platform, early, &json, &String::from_utf8_lossy(&sig), &key)
}

/// Manifest der neuesten freigegebenen Version.
pub fn latest_of(platform: Platform) -> Result<Manifest> {
    fetch_verified(
        platform,
        false,
        &latest_url(platform.manifest_name()),
        &latest_url(platform.sig_name()),
    )
}

/// Liste der Releases (öffentliche GitHub-API, ohne Anmeldung) – enthält auch Vorabversionen.
pub fn releases_api_url() -> String {
    format!("https://api.github.com/repos/{RELEASES_REPO}/releases?per_page=30")
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// Nur für den Hinweis zum alten Stable-Kanal. Die unsignierte API darf
/// niemals ein Paket freigeben oder eine ungültige Signatur ersetzen.
#[cfg(target_os = "linux")]
pub fn ohne_linux_manifest() -> bool {
    let url = format!("https://api.github.com/repos/{RELEASES_REPO}/releases/latest");
    fetch(&url, SMALL_MAX).is_ok_and(|json| altes_release(&json))
}

#[cfg(any(target_os = "linux", test))]
fn altes_release(json: &[u8]) -> bool {
    let Ok(r) = serde_json::from_slice::<ApiRelease>(json) else {
        return false;
    };
    !r.draft
        && r.tag_name.strip_prefix('v').is_some_and(release_version)
        && r.assets.iter().any(|a| a.name == Platform::Windows.manifest_name())
        && !r
            .assets
            .iter()
            .any(|a| matches!(a.name.as_str(), "manifest-linux.json" | "manifest-linux.sig"))
}

fn release_version(v: &str) -> bool {
    v.len() <= 32
        && v.split('.').count() == 3
        && v.split('.').all(|teil| {
            (teil == "0" || !teil.starts_with('0'))
                && teil.bytes().all(|b| b.is_ascii_digit())
                && teil.parse::<u32>().is_ok()
        })
}

/// Neueste Version aus der Release-Liste, Vorabversionen eingeschlossen. Nur Tags der Form
/// `v1.2.3` und bei Early Access auch `v1.2.3-early` zählen – die Version landet in einer URL.
fn newest_version(json: &[u8], platform: Platform, kanal: Kanal) -> Option<String> {
    if kanal == Kanal::Stabil {
        return None;
    }
    let list: Vec<ApiRelease> = serde_json::from_slice(json).ok()?;
    list.into_iter()
        .filter(|r| {
            !r.draft
                && [platform.manifest_name(), platform.sig_name()]
                    .iter()
                    .all(|name| r.assets.iter().any(|a| a.name == *name))
        })
        .filter_map(|r| r.tag_name.strip_prefix('v').map(str::to_string))
        .filter(|v| {
            release_version(v) || (kanal == Kanal::EarlyAccess && v.strip_suffix(EARLY).is_some_and(release_version))
        })
        .max_by(|a, b| {
            crate::kern::version::compare_versions(a.trim_end_matches(EARLY), b.trim_end_matches(EARLY))
                .then_with(|| b.ends_with(EARLY).cmp(&a.ends_with(EARLY)))
        })
}

/// Manifest der neuesten Version für den Kanal. Beta: auch Vorabversionen; klappt die Abfrage der
/// Release-Liste nicht, gilt die neueste freigegebene Version.
pub fn latest_for(kanal: Kanal) -> Result<Manifest> {
    latest_for_platform(Platform::Windows, kanal)
}

/// Wie `latest_for`, für ein bestimmtes System.
pub fn latest_for_platform(platform: Platform, kanal: Kanal) -> Result<Manifest> {
    if kanal == Kanal::Stabil {
        return latest_of(platform);
    }
    let newest = fetch(&releases_api_url(), 4 * SMALL_MAX)
        .ok()
        .and_then(|json| newest_version(&json, platform, kanal));
    match newest {
        Some(v) => version_of(platform, &v),
        None => latest_of(platform),
    }
}

/// Manifest einer bestimmten Version (z. B. für „Was ist neu?“).
pub fn for_version(version: &str) -> Result<Manifest> {
    version_of(Platform::Windows, version)
}

pub fn version_of(platform: Platform, version: &str) -> Result<Manifest> {
    if !release_version(version.strip_suffix(EARLY).unwrap_or(version)) {
        bail!("Ungültiger Release-Tag");
    }
    let manifest = fetch_verified(
        platform,
        version.ends_with(EARLY),
        &version_url(version, platform.manifest_name()),
        &version_url(version, platform.sig_name()),
    )?;
    if manifest.release_tag() != version {
        bail!("Signiertes Manifest passt nicht zum Release-Tag");
    }
    Ok(manifest)
}

/// Stimmen Größe und SHA256 der Datei mit dem Manifest-Eintrag?
pub fn check_file(path: &Path, entry: &FileEntry) -> Result<()> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size != entry.size || file_sha256(path)? != entry.sha256 {
        bail!("Die heruntergeladene Datei ist beschädigt oder verändert – Update verworfen.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn fehlendes_linux_manifest_und_unvollstaendige_signatur_unterscheiden() {
        let alt = br#"{"tag_name":"v0.4.8","assets":[{"name":"manifest.json"}]}"#;
        assert!(altes_release(alt));
        for datei in ["manifest-linux.json", "manifest-linux.sig"] {
            let teil = serde_json::json!({"tag_name":"v0.5.0","assets":[{"name":"manifest.json"},{"name":datei}]});
            assert!(!altes_release(&serde_json::to_vec(&teil).unwrap()));
        }
        assert!(!altes_release(b"{}"));
    }
    #[test]
    fn newest_version_includes_prereleases_but_not_drafts() {
        let assets = serde_json::json!([{"name":"manifest.json"},{"name":"manifest.sig"}]);
        let list = serde_json::json!([
            {"tag_name":"v0.4.9","assets":assets},
            {"tag_name":"v0.4.10","prerelease":true,"assets":assets},
            {"tag_name":"v0.4.11-early","prerelease":true,"assets":assets},
            {"tag_name":"v0.5.0","draft":true,"assets":assets},
            {"tag_name":"v0.6.0-rc1","assets":assets},
            {"tag_name":"v9/../../x","assets":assets},
            {"tag_name":"v9..1","assets":assets},
            {"tag_name":"v8.0.0","assets":[{"name":"manifest.json"}]},
            {"tag_name":"v1.0.0","assets":[{"name":"manifest-linux.json"},{"name":"manifest-linux.sig"}]}
        ]);
        let json = serde_json::to_vec(&list).unwrap();
        assert_eq!(newest_version(&json, Platform::Windows, Kanal::Stabil), None);
        assert_eq!(
            newest_version(&json, Platform::Windows, Kanal::EarlyAccess).as_deref(),
            Some("0.4.11-early")
        );
        assert_eq!(
            newest_version(&json, Platform::Windows, Kanal::Beta).as_deref(),
            Some("0.4.10")
        );
        assert_eq!(
            newest_version(&json, Platform::Linux, Kanal::Beta).as_deref(),
            Some("1.0.0")
        );
        assert_eq!(newest_version(b"[]", Platform::Windows, Kanal::Beta), None);
        assert_eq!(newest_version(b"kein json", Platform::Windows, Kanal::Beta), None);
    }

    #[test]
    fn early_access_ist_signiert_und_getrennt() {
        for (platform, json) in [
            (
                Platform::Windows,
                make_manifest("1.2.3-early", &[("x64", b"exe")], "").unwrap(),
            ),
            (
                Platform::Linux,
                make_linux_manifest("1.2.3-early", &[("amd64", b"deb")], "").unwrap(),
            ),
        ] {
            let sig = sign(&json, &SEED);
            assert!(verify_for(platform, &json, &sig, &key()).is_err());
            let m = verify_release(platform, true, &json, &sig, &key()).unwrap();
            assert_eq!(m.version, "1.2.3");
            assert_eq!(m.release_tag(), "1.2.3-early");
        }
    }

    #[test]
    fn mehrdeutige_dateien_ablehnen() {
        let mut m: Manifest = serde_json::from_slice(&sample()).unwrap();
        m.files.push(m.files[0].clone());
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_manifest(&json, &sig, &key()).is_err());
        m.files.pop();
        m.files[0].size = 0;
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_manifest(&json, &sig, &key()).is_err());
    }

    use super::*;

    const SEED: [u8; 32] = [7u8; 32];

    fn signed(json: &[u8]) -> (Vec<u8>, String) {
        (json.to_vec(), sign(json, &SEED))
    }

    fn key() -> [u8; 32] {
        public_from_seed(&SEED)
    }

    fn sample() -> Vec<u8> {
        make_manifest("0.5.0", &[("x64", b"exe"), ("arm64", b"arm")], "Notizen").unwrap()
    }

    #[test]
    fn linux_manifest_roundtrip() {
        let json = make_linux_manifest("v0.5.0", &[("amd64", b"deb-inhalt"), ("arm64", b"arm")], "Notizen").unwrap();
        let (json, sig) = signed(&json);
        let m = verify_for(Platform::Linux, &json, &sig, &key()).unwrap();
        assert_eq!(m.version, "0.5.0");
        assert_eq!(m.files[0].file, "update-agent_0.5.0_amd64.deb");
        assert_eq!(m.files[0].size, 10);
        assert_eq!(m.files[1].arch, "arm64");
        assert_eq!(m.files[1].file, "update-agent_0.5.0_arm64.deb");
        assert_eq!(m.files[1].sha256, sha256_hex(b"arm"));
    }

    #[test]
    fn linux_manifest_knows_only_amd64_and_arm64() {
        assert!(make_linux_manifest("0.5.0", &[("armhf", b"x")], "").is_err());
        assert!(make_linux_manifest("0.5.0", &[], "").is_err());
        // Auch ein signiertes Manifest mit fremder Architektur oder vertauschtem Dateinamen wird abgelehnt.
        let mut m: Manifest =
            serde_json::from_slice(&make_linux_manifest("0.5.0", &[("amd64", b"x")], "").unwrap()).unwrap();
        m.files[0].arch = "arm64".into(); // Dateiname nennt noch amd64
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
        m.files[0].arch = "i386".into();
        m.files[0].file = "update-agent_0.5.0_i386.deb".into();
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
    }

    #[test]
    fn splits_arch_and_path() {
        assert_eq!(split_spec("amd64=out/a.deb", "--deb").unwrap(), ("amd64", "out/a.deb"));
        // Der Pfad darf selbst ein "=" enthalten.
        assert_eq!(split_spec("x64=C:/a=b.exe", "--exe").unwrap(), ("x64", "C:/a=b.exe"));
        assert!(split_spec("out/a.deb", "--deb")
            .unwrap_err()
            .to_string()
            .contains("--deb"));
    }

    #[test]
    fn linux_arch_from_kernel_name() {
        assert_eq!(linux_arch("x86_64"), Some("amd64"));
        assert_eq!(linux_arch("aarch64"), Some("arm64"));
        assert_eq!(linux_arch("armv7l"), None);
        assert_eq!(linux_arch(""), None);
    }

    #[test]
    fn manifests_do_not_mix_between_systems() {
        // Ein Linux-Manifest gilt nie als Windows-Manifest und umgekehrt.
        let (json, sig) = signed(&make_linux_manifest("0.5.0", &[("amd64", b"x")], "").unwrap());
        assert!(verify_manifest(&json, &sig, &key()).is_err());
        let (json, sig) = signed(&sample());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
    }

    #[test]
    fn linux_file_name_must_match_version() {
        let mut m: Manifest =
            serde_json::from_slice(&make_linux_manifest("0.5.0", &[("amd64", b"x")], "").unwrap()).unwrap();
        m.files[0].file = "update-agent_0.4.0_amd64.deb".into();
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
        m.files[0].file = "../../etc/passwd".into();
        let (json, sig) = signed(&serde_json::to_vec(&m).unwrap());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
        // Version mit Pfadzeichen
        let (json, sig) = signed(&make_linux_manifest("0.5/../1", &[("amd64", b"x")], "").unwrap());
        assert!(verify_for(Platform::Linux, &json, &sig, &key()).is_err());
    }

    #[test]
    fn verteilung_nur_signiert_und_stabil() {
        let json = sample();
        assert_eq!(
            verify_manifest(&json, &sign(&json, &SEED), &key()).unwrap().rollout,
            100
        );
        assert_eq!(mit_rollout(&json, 100).unwrap(), json);
        let teil = mit_rollout(&json, 15).unwrap();
        assert!(verify_manifest(&teil, &sign(&json, &SEED), &key()).is_err());
        assert_eq!(verify_manifest(&teil, &sign(&teil, &SEED), &key()).unwrap().rollout, 15);
        assert!(mit_rollout(&json, 101).is_err());
        let mut falsch: Manifest = serde_json::from_slice(&json).unwrap();
        falsch.rollout = 101;
        let ungueltig = serde_json::to_vec(&falsch).unwrap();
        assert!(verify_manifest(&ungueltig, &sign(&ungueltig, &SEED), &key()).is_err());
        assert!(!in_gruppe(99, None, "1"));
        assert!(in_gruppe(100, None, "1"));
        for i in 0..1000 {
            let id = i.to_string();
            let drin = |anteil| in_gruppe(anteil, Some(&id), "1");
            assert!(!drin(0));
            assert!(!drin(25) || drin(50));
        }
    }

    #[test]
    fn roundtrip_ok() {
        let (json, sig) = signed(&sample());
        let m = verify_manifest(&json, &sig, &key()).unwrap();
        assert_eq!(m.version, "0.5.0");
        assert_eq!(m.files.len(), 2);
        let x64 = pick_file(&m, "x64").unwrap();
        assert_eq!(x64.file, "update-agent.exe");
        assert_eq!(x64.sha256, sha256_hex(b"exe"));
        assert_eq!(x64.size, 3);
        assert_eq!(m.notes, "Notizen");
    }

    #[test]
    fn manifest_roundtrip_bytes_exact() {
        let (mut json, sig) = signed(&sample());
        json.push(b'\n');
        assert!(verify_manifest(&json, &sig, &key()).is_err());
        assert!(!sample().starts_with(&[0xEF, 0xBB, 0xBF]), "kein BOM");
    }

    #[test]
    fn sig_with_trailing_newline_ok() {
        let (json, sig) = signed(&sample());
        assert!(verify_manifest(&json, &format!("{sig}\r\n"), &key()).is_ok());
    }

    #[test]
    fn wrong_key_rejected() {
        let (json, sig) = signed(&sample());
        let other = public_from_seed(&[8u8; 32]);
        let e = verify_manifest(&json, &sig, &other).unwrap_err();
        assert_eq!(e.to_string(), "Signatur ungültig");
    }

    #[test]
    fn wrong_product_rejected() {
        let json = br#"{"product":"x","version":"0.5.0","notes":"","files":[{"arch":"x64","file":"update-agent.exe","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":1}]}"#;
        let (json, sig) = signed(json);
        assert!(verify_manifest(&json, &sig, &key()).is_err());
    }

    #[test]
    fn unknown_arch_rejected() {
        assert!(make_manifest("0.5.0", &[("ia64", b"x")], "").is_err());
        let json = br#"{"product":"update-agent","version":"0.5.0","notes":"","files":[{"arch":"x64","file":"evil.exe","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":1}]}"#;
        let (json, sig) = signed(json);
        assert!(verify_manifest(&json, &sig, &key()).is_err());
    }

    #[test]
    fn prerelease_rejected() {
        let json = make_manifest("0.5.0-beta", &[("x64", b"exe")], "").unwrap();
        let (json, sig) = signed(&json);
        assert!(verify_manifest(&json, &sig, &key()).is_err());
    }

    #[test]
    fn bad_sha_rejected() {
        let json = br#"{"product":"update-agent","version":"0.5.0","notes":"","files":[{"arch":"x64","file":"update-agent.exe","sha256":"000000000000000000000000000000000000000000000000000000000000000","size":1}]}"#;
        let (json, sig) = signed(json);
        assert!(verify_manifest(&json, &sig, &key()).is_err());
    }

    #[test]
    fn garbage_sig_rejected() {
        assert!(verify_manifest(&sample(), "!!!", &key()).is_err());
        assert!(verify_manifest(&sample(), "", &key()).is_err());
        assert!(verify_manifest(&sample(), &encode(&[1u8; 10]), &key()).is_err());
    }

    #[test]
    fn decode_key_lengths() {
        assert!(decode_key(&encode(&[1u8; 31])).is_err());
        assert!(decode_key(&encode(&[1u8; 33])).is_err());
        assert_eq!(decode_key(&format!(" {}\n", encode(&[1u8; 32]))).unwrap(), [1u8; 32]);
    }

    #[test]
    fn empty_pubkey_disables_ota() {
        assert_eq!(parse_public_key(""), None);
        assert_eq!(parse_public_key("  \n"), None);
        assert_eq!(parse_public_key(&encode(&key())), Some(key()));
    }

    #[test]
    fn pick_file_by_arch() {
        let m = |archs: &[&str]| Manifest {
            product: PRODUCT.into(),
            version: "1.0.0".into(),
            rollout: 100,
            notes: String::new(),
            files: archs
                .iter()
                .map(|a| FileEntry {
                    arch: a.to_string(),
                    file: String::new(),
                    sha256: String::new(),
                    size: 0,
                })
                .collect(),
        };
        assert_eq!(pick_file(&m(&["x64", "arm64"]), "arm64").unwrap().arch, "arm64");
        assert_eq!(pick_file(&m(&["x64"]), "arm64").unwrap().arch, "x64");
        assert_eq!(pick_file(&m(&["x64", "arm64"]), "x64").unwrap().arch, "x64");
        assert!(pick_file(&m(&["arm64"]), "x64").is_none());
    }

    #[test]
    fn arch_names() {
        assert_eq!(arch_name(0xAA64), Some("arm64"));
        assert_eq!(arch_name(0x8664), Some("x64"));
        assert_eq!(arch_name(0x014c), None);
    }

    #[test]
    fn urls() {
        assert_eq!(
            latest_url("manifest.json"),
            "https://github.com/dytonpictures/update-agent/releases/latest/download/manifest.json"
        );
        assert_eq!(
            version_url("0.5.0", "update-agent.exe"),
            "https://github.com/dytonpictures/update-agent/releases/download/v0.5.0/update-agent.exe"
        );
    }

    #[test]
    fn nur_echte_teilmenge_fortsetzen() {
        assert!(!fortsetzen(1, 120, 400));
        assert!(fortsetzen(2, 120, 400));
        assert!(!fortsetzen(2, 0, 400));
        assert!(!fortsetzen(2, 400, 400));
        assert!(!fortsetzen(2, 450, 400));
        assert!(!fortsetzen(3, 120, 400));
        let f = fortschritt(400, 220, 120, Duration::from_secs(2), 2);
        assert_eq!(f.geladen, 220);
        assert_eq!(f.bytes_pro_sekunde, 50);
        assert_eq!(fortschritt(400, 0, 120, Duration::ZERO, 2).bytes_pro_sekunde, 0);
    }

    #[test]
    fn curl_args_safe() {
        let a = curl_args("https://x/y", 42, None);
        assert_eq!(a[0], "-q");
        let has = |k: &str, v: &str| a.windows(2).any(|w| w[0] == k && w[1] == v);
        assert!(has("--proto", "=https"));
        assert!(has("--proto-redir", "=https"));
        assert!(has("--max-filesize", "42"));
        assert!(a.contains(&"--fail".to_string()));
        assert_eq!(a.last().unwrap(), "https://x/y");
        let b = curl_args("https://x/y", 1, Some(Path::new(r"C:\t\a.exe")));
        assert!(b.windows(2).any(|w| w[0] == "--output" && w[1] == r"C:\t\a.exe"));
        assert_eq!(b.last().unwrap(), "https://x/y");
    }

    #[test]
    fn sha256_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
