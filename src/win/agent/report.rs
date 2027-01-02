//! Fehlerberichte (#14) – Versand nur nach Vorschau und Klick.
//!
//! Der Bericht enthält Version, Windows-Version, Architektur, eine anonyme Kennung, fehlgeschlagene
//! Updates und die letzten Log-Zeilen. Benutzername, PC-Name und Profilpfad werden durch Platzhalter
//! ersetzt. Der Nutzer sieht den Text vorher und kann ihn ändern; der Versand erfolgt an das feste Supabase-Projekt.
//! Ohne eingebautes Projekt sind die signierte Freischaltung und der GitHub-Entwurf getrennte Optionen.
//!
//! Die anonyme Kennung sind 16 Zufallsbytes (nicht aus Benutzer, PC oder Hardware abgeleitet). Sie
//! zeigt nur, welche Berichte vom selben PC kommen, und gibt keinerlei Rechte frei.

use crate::win::daten::store::Zustand;
use anyhow::{bail, Context, Result};

/// Feste Adresse – andere Ziele öffnet der Bericht nie.
const ISSUE_BASE: &str = "https://github.com/dytonpictures/update-agent/issues/new";
/// Browser und GitHub kommen mit längeren Adressen nicht zuverlässig klar.
const MAX_URL: usize = 7000;
const LOG_LINES: usize = 100;

// ---------------------------------------------------------------------------
// Anonyme Kennung
// ---------------------------------------------------------------------------

/// `ua-` und 32 Hex-Zeichen.
pub fn is_valid_id(s: &str) -> bool {
    s.strip_prefix("ua-")
        .is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn id_from_bytes(bytes: &[u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("ua-{hex}")
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(alg: isize, buf: *mut u8, len: u32, flags: u32) -> i32;
}

fn random_id() -> Result<String> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut bytes = [0u8; 16];
    let status = unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        bail!("Zufallszahl nicht verfügbar (0x{status:08X})");
    }
    Ok(id_from_bytes(&bytes))
}

/// Die anonyme Kennung dieses PCs; beim ersten Mal neu erzeugt.
pub fn anon_id() -> String {
    if let Some(s) = Zustand::aktuell().report_id {
        if is_valid_id(s.trim()) {
            return s.trim().to_string();
        }
    }
    reset_id().unwrap_or_else(|_| "ua-unbekannt".into())
}

/// Neue Kennung erzeugen (Knopf „Kennung zurücksetzen“).
pub fn reset_id() -> Result<String> {
    let id = random_id()?;
    Zustand::aendern(|s| s.report_id = Some(id.clone())).context("Kennung speichern")?;
    Ok(id)
}

// ---------------------------------------------------------------------------
// Automatische Erkennung: „Es ist ein Fehler passiert“
// ---------------------------------------------------------------------------

/// Einen Fehler für den Hinweis beim nächsten Öffnen merken (überschreibt einen älteren).
pub fn note_problem(what: &str) {
    let line = format!(
        "{} – {}",
        crate::win::system::sys::local_now().stamp(),
        what.lines().next().unwrap_or(what)
    );
    let _ = Zustand::aendern(|s| s.pending_problem = Some(line));
}

/// Gemerkter Fehler, falls einer da ist.
pub fn pending_problem() -> Option<String> {
    let s = Zustand::aktuell().pending_problem?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.chars().take(300).collect())
}

/// Hinweis erledigt (Bericht geöffnet oder „Nicht melden“).
pub fn clear_problem() {
    let _ = Zustand::aendern(|s| s.pending_problem = None);
}

// ---------------------------------------------------------------------------
// Bericht
// ---------------------------------------------------------------------------

/// Persönliches, das im Bericht durch Platzhalter ersetzt wird.
pub struct Private {
    pub user: String,
    pub computer: String,
    pub profile: String,
    /// Domäne oder Arbeitsgruppe (bei Firmen-PCs oft der Firmenname).
    pub domain: String,
}

impl Private {
    pub fn current() -> Self {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        Self {
            user: env("USERNAME"),
            computer: env("COMPUTERNAME"),
            profile: env("USERPROFILE"),
            domain: env("USERDOMAIN"),
        }
    }
}

/// Ersetzt `needle` (ohne Groß-/Kleinschreibung) durch `with`. Mit `whole_word` nur, wenn davor und
/// danach kein Buchstabe und keine Ziffer steht – ein Benutzer „Max“ macht so nicht „Maximum“ kaputt.
fn replace_ci(text: &str, needle: &str, with: &str, whole_word: bool) -> String {
    if needle.chars().count() < 2 {
        return text.to_string();
    }
    // Zeichen für Zeichen vergleichen (jedes in Kleinschreibung): So bleiben die Positionen gleich, auch
    // wenn ein Zeichen klein geschrieben länger wird (z. B. „İ“). Früher wurde dann gar nichts ersetzt.
    let lower = |c: char| c.to_lowercase().collect::<String>();
    let chars: Vec<char> = text.chars().collect();
    let needle: Vec<String> = needle.chars().map(lower).collect();
    let is_word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let hit = chars.len() - i >= needle.len()
            && chars[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(c, n)| lower(*c) == *n)
            && (!whole_word
                || (!is_word(i.checked_sub(1).and_then(|p| chars.get(p))) && !is_word(chars.get(i + needle.len()))));
        if hit {
            out.push_str(with);
            i += needle.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Benutzername, PC-Name und Profilpfad durch Platzhalter ersetzen.
pub fn redact(text: &str, p: &Private) -> String {
    let mut t = replace_ci(text, &p.profile, "%USERPROFILE%", false);
    if let Some(sid) = crate::win::daten::ablage::sid() {
        t = replace_ci(&t, sid, "<Konto>", true);
    }
    t = replace_ci(&t, &p.computer, "<PC>", true);
    t = replace_ci(&t, &p.domain, "<Domäne>", true);
    replace_ci(&t, &p.user, "<Benutzer>", true)
}

/// Inhalt eines Berichts (alles schon gesammelt – `build` ist eine reine Funktion).
pub struct Facts {
    pub version: String,
    pub windows: String,
    pub arch: String,
    pub id: String,
    pub problem: Option<String>,
    pub failures: Vec<String>,
    pub log_tail: Vec<String>,
}

/// Berichtstext (Markdown, wie er im GitHub-Issue steht), mit Platzhaltern statt Persönlichem.
pub fn build(f: &Facts, private: &Private) -> String {
    let mut s = String::from("**Was ist passiert?**\n(bitte kurz beschreiben)\n\n");
    if let Some(p) = &f.problem {
        s.push_str(&format!("**Erkannter Fehler:** {p}\n\n"));
    }
    s.push_str(&format!(
        "| | |\n|---|---|\n| Version | {} |\n| Windows | {} |\n| Architektur | {} |\n| Kennung | {} |\n\n",
        f.version, f.windows, f.arch, f.id
    ));
    if !f.failures.is_empty() {
        s.push_str("**Fehlgeschlagene Updates**\n");
        for l in &f.failures {
            s.push_str(&format!("- {l}\n"));
        }
        s.push('\n');
    }
    s.push_str("**Letzte Log-Zeilen**\n```\n");
    for l in &f.log_tail {
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("```\n");
    redact(&s, private)
}

/// Prozent-Kodierung für einen Wert in der Adresse.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Adresse eines vorausgefüllten GitHub-Issues. Ist sie zu lang, werden die ältesten Log-Zeilen
/// weggelassen (der Anfang des Berichts mit Beschreibung und Version bleibt immer stehen).
pub fn issue_url(title: &str, body: &str) -> String {
    let make = |b: &str| format!("{ISSUE_BASE}?labels=bug&title={}&body={}", encode(title), encode(b));
    let url = make(body);
    if url.len() <= MAX_URL {
        return url;
    }
    let lines: Vec<&str> = body.lines().collect();
    let log_start = lines.iter().position(|l| *l == "```").map_or(lines.len(), |p| p + 1);
    let mut skip = 0;
    loop {
        let head = &lines[..log_start];
        let rest = &lines[(log_start + skip).min(lines.len())..];
        let b = format!("{}\n(… ältere Zeilen gekürzt)\n{}", head.join("\n"), rest.join("\n"));
        let url = make(&b);
        if url.len() <= MAX_URL || log_start + skip >= lines.len() {
            return if url.len() <= MAX_URL {
                url
            } else {
                make(&head.join("\n"))
            };
        }
        skip += 1;
    }
}

/// Die letzten Zeilen der Logdatei.
fn log_tail() -> Vec<String> {
    let text = std::fs::read_to_string(crate::win::daten::store::log_path()).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..]
        .iter()
        .map(|l| l.to_string())
        .collect()
}

/// Bericht aus dem aktuellen Zustand zusammenstellen.
pub fn collect(failures: Vec<String>) -> String {
    let facts = Facts {
        version: match crate::win::agent::selfupdate::channel() {
            crate::win::agent::selfupdate::Kanal::EarlyAccess => format!("{} (Early Access)", crate::VERSION),
            crate::win::agent::selfupdate::Kanal::Beta => format!("{} (Beta)", crate::VERSION),
            crate::win::agent::selfupdate::Kanal::Stabil => crate::VERSION.to_string(),
        },
        windows: crate::win::system::sys::windows_version(),
        arch: crate::kern::ota::native_arch().to_string(),
        id: anon_id(),
        problem: pending_problem(),
        failures,
        log_tail: log_tail(),
    };
    build(&facts, &Private::current())
}

/// Im Build ist nur die öffentliche Projektkennung erlaubt. Kein Token und keine frei wählbare URL.
fn adresse(projekt: &str) -> Option<String> {
    (projekt.len() == 20 && projekt.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        .then(|| format!("https://{projekt}.supabase.co/functions/v1/reports"))
}

#[derive(Clone)]
pub struct Ziel(String);

pub fn ziel() -> Option<Ziel> {
    adresse(option_env!("REPORT_PROJECT_REF")?).map(Ziel)
}

// Maßgeblich ist der installierte Build, auch nach einem Wechsel des Update-Kanals.
fn berichtsversion() -> &'static str {
    if option_env!("REPORT_EARLY") == Some("true") {
        concat!(env!("CARGO_PKG_VERSION"), "-early")
    } else {
        env!("CARGO_PKG_VERSION")
    }
}

fn freigabe(daten: &[u8], key: &[u8; 32]) -> Result<Ziel> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Freigabe {
        projekt: String,
        signatur: String,
    }
    let f: Freigabe = serde_json::from_slice(daten)?;
    let url = adresse(&f.projekt).context("Projektkennung ungültig")?;
    let text = format!("update-agent/reports/v{}/{}", berichtsversion(), f.projekt);
    crate::kern::ota::signatur_pruefen(text.as_bytes(), &f.signatur, key)?;
    Ok(Ziel(url))
}

/// Nur nach Klick. Kein Bericht und keine Kennung gehen an GitHub.
pub fn nachladen() -> Result<Ziel> {
    use crate::kern::ota;
    let key = ota::public_key().context("Öffentlicher Schlüssel fehlt")?;
    let url = ota::version_url(berichtsversion(), "berichte.json");
    freigabe(&ota::fetch(&url, 1024)?, &key)
}

pub fn pruefen(text: &str) -> Result<()> {
    if text.len() > 32768 {
        bail!("Bitte den Bericht auf höchstens 32 KiB kürzen.");
    }
    if !text.lines().any(|l| {
        l.strip_prefix("| Kennung | ")
            .and_then(|s| s.strip_suffix(" |"))
            .is_some_and(|id| is_valid_id(id) && !id.bytes().any(|b| b.is_ascii_uppercase()))
    }) {
        bail!("Die Kennungszeile fehlt. Bitte Bericht erneut öffnen.");
    }
    Ok(())
}

pub fn senden(Ziel(url): Ziel, text: String) -> Result<()> {
    use crate::win::system::{ps, sys};
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    pruefen(&text)?;
    // Keine Weiterleitung, keine curlrc, kein Bericht in der Prozessliste oder Debug-Ausgabe.
    let mut cmd = Command::new(sys::system_tool("curl.exe"));
    cmd.creation_flags(ps::CREATE_NO_WINDOW).args([
        "-q",
        "--silent",
        "--proto",
        "=https",
        "--max-time",
        "25",
        "--connect-timeout",
        "8",
        "--header",
        "Content-Type: text/plain; charset=utf-8",
        "--data-binary",
        "@-",
        "--output",
        "NUL",
        "--write-out",
        "%{http_code}",
        &url,
    ]);
    let out = sys::mit_eingabe(
        &mut cmd,
        text.into_bytes(),
        std::time::Duration::from_secs(30),
        "Fehlerbericht",
    )?;
    match (out.status.success(), out.stdout.as_slice()) {
        (true, b"204") => Ok(()),
        (_, b"429") => bail!("Zu viele Meldungen. Bitte später erneut versuchen."),
        (_, b"413") => bail!("Bitte den Bericht kürzen."),
        (_, b"422") => bail!("Kennung nicht erkannt. Bitte den Bericht erneut öffnen."),
        _ => bail!("Versand nicht bestätigt. Bitte später erneut versuchen."),
    }
}

/// Vorausgefülltes Issue im Browser öffnen (nur die feste GitHub-Adresse).
pub fn open_in_browser(body: &str) -> Result<()> {
    let url = issue_url("Fehlerbericht", body);
    if !url.starts_with(ISSUE_BASE) {
        bail!("Unerwartete Adresse");
    }
    crate::win::system::sys::open_url(&url)
}

#[cfg(test)]
mod tests {
    #[test]
    fn nur_signiertes_projekt_der_eigenen_version() {
        use crate::kern::ota;
        let seed = [7u8; 32];
        let key = ota::public_from_seed(&seed);
        let projekt = "abcdefghijklmnopqrst";
        let tag = if std::env::var("REPORT_EARLY").as_deref() == Ok("true") {
            concat!(env!("CARGO_PKG_VERSION"), "-early")
        } else {
            env!("CARGO_PKG_VERSION")
        };
        assert_eq!(super::berichtsversion(), tag);
        let text = format!("update-agent/reports/v{tag}/{projekt}");
        let signatur = ota::sign(text.as_bytes(), &seed);
        let json = serde_json::json!({ "projekt": projekt, "signatur":signatur }).to_string();
        assert!(super::freigabe(json.as_bytes(), &key).is_ok());
        assert!(super::freigabe(json.replace(projekt, "aaaaaaaaaaaaaaaaaaaa").as_bytes(), &key).is_err());
        let andere = if super::berichtsversion().ends_with("-early") {
            env!("CARGO_PKG_VERSION")
        } else {
            concat!(env!("CARGO_PKG_VERSION"), "-early")
        };
        let fremd = format!("update-agent/reports/v{andere}/{projekt}");
        let sig = ota::sign(fremd.as_bytes(), &seed);
        let falsch = serde_json::json!({ "projekt":projekt, "signatur":sig }).to_string();
        assert!(super::freigabe(falsch.as_bytes(), &key).is_err());
        let signatur = ota::sign(b"update-agent/reports/v0.0.1/abcdefghijklmnopqrst", &seed);
        let alt = serde_json::json!({ "projekt":projekt, "signatur":signatur }).to_string();
        assert!(super::freigabe(alt.as_bytes(), &key).is_err());
    }
    #[test]
    fn berichtsziel_und_vorschau() {
        assert!(super::adresse("abcdefghijklmnopqrst").is_some());
        for ziel in [
            "",
            "http://example.org/a",
            "a.bbbbbbbbbbbbbbbbbb",
            "abcdefghijklmnopqrs/",
        ] {
            assert!(super::adresse(ziel).is_none());
        }
        let text = "| Kennung | ua-0123456789abcdef0123456789abcdef |";
        assert!(super::pruefen(text).is_ok());
        assert!(super::pruefen("ohne Kennung").is_err());
        assert!(super::pruefen(&format!("{text}\n{}", "x".repeat(32768))).is_err());
    }

    use super::*;

    fn me() -> Private {
        Private {
            user: "Max".into(),
            computer: "BUERO-PC".into(),
            profile: r"C:\Users\Max".into(),
            domain: "FIRMA".into(),
        }
    }

    #[test]
    fn makes_valid_ids() {
        let id = id_from_bytes(&[0xAB; 16]);
        assert_eq!(id, format!("ua-{}", "ab".repeat(16)));
        assert!(is_valid_id(&id));
        assert!(!is_valid_id("ua-123"));
        assert!(!is_valid_id(&format!("xx-{}", "ab".repeat(16))));
    }

    #[test]
    fn redacts_user_computer_and_profile() {
        let t = redact(
            r"Log C:\users\max\AppData\x – Benutzer max auf buero-pc, Maximum bleibt",
            &me(),
        );
        assert_eq!(
            t,
            r"Log %USERPROFILE%\AppData\x – Benutzer <Benutzer> auf <PC>, Maximum bleibt"
        );
        // Zu kurze Namen werden nicht ersetzt (sonst wäre jedes „a“ weg).
        let p = Private {
            user: "a".into(),
            computer: String::new(),
            profile: String::new(),
            domain: String::new(),
        };
        assert_eq!(redact("a b a", &p), "a b a");
    }

    #[test]
    fn redacts_even_when_text_has_special_letters() {
        // „İ“ wird klein geschrieben zu zwei Zeichen – früher blieb dann ALLES ungeschwärzt.
        let t = redact(r"İstanbul: C:\Users\Max\x, max@FIRMA, PC buero-pc", &me());
        assert_eq!(t, r"İstanbul: %USERPROFILE%\x, <Benutzer>@<Domäne>, PC <PC>");
        // Auch der Name selbst darf solche Zeichen enthalten.
        let p = Private {
            user: "İlker".into(),
            computer: String::new(),
            profile: String::new(),
            domain: String::new(),
        };
        assert_eq!(redact("Benutzer İLKER", &p), "Benutzer <Benutzer>");
    }

    #[test]
    fn builds_report_with_facts() {
        let f = Facts {
            version: "0.4.6".into(),
            windows: "Windows 11 Pro 24H2 (26100)".into(),
            arch: "x64".into(),
            id: "ua-00".into(),
            problem: Some("Suche fehlgeschlagen bei Max".into()),
            failures: vec!["vlc: Installer-Fehler".into()],
            log_tail: vec![r"[..] C:\Users\Max\x".into()],
        };
        let r = build(&f, &me());
        assert!(r.contains("| Version | 0.4.6 |"));
        assert!(r.contains("Suche fehlgeschlagen bei <Benutzer>"));
        assert!(r.contains("- vlc: Installer-Fehler"));
        assert!(r.contains(r"[..] %USERPROFILE%\x"));
        assert!(!r.contains("Max"));
    }

    #[test]
    fn issue_url_is_encoded_and_bounded() {
        let u = issue_url("Fehlerbericht", "a b&c");
        assert_eq!(u, format!("{ISSUE_BASE}?labels=bug&title=Fehlerbericht&body=a%20b%26c"));
        let mut body = String::from("Kopf\n```\n");
        for n in 0..2000 {
            body.push_str(&format!("Zeile {n} mit etwas Text\n"));
        }
        body.push_str("```\n");
        let u = issue_url("Fehlerbericht", &body);
        assert!(u.len() <= MAX_URL, "{}", u.len());
        assert!(u.contains("Kopf"));
        assert!(u.contains(&encode("Zeile 1999")), "neueste Zeilen bleiben");
        assert!(!u.contains(&encode("Zeile 0 ")), "älteste fallen weg");
    }
}
