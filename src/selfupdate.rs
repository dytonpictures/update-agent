//! Selbst-Update über die GitHub CLI (Anmeldung des Benutzers, privates Repo).
//!
//! Ablauf: neueste Release-Version abfragen → EXE + Prüfsumme in einen frischen Temp-Ordner laden →
//! SHA256 prüfen → die neue EXE mit `install-self` per UAC starten (ersetzt die installierte Version).
//!
//! Sicherheit: gh nur aus Program Files (nie über PATH), gh läuft nie mit Adminrechten. Die Prüfsumme
//! stammt aus demselben Release – sie schützt vor beschädigten Downloads, nicht vor einem
//! kompromittierten Repo (dafür braucht es die Code-Signierung).

use crate::apps::compare_versions;
use crate::installer::{self, Options};
use crate::ps::{self, CREATE_NO_WINDOW};
use crate::sys;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::cmp::Ordering;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

pub const REPO: &str = "dytonpictures/update-agent";

/// Hinweis, wenn gh fehlt oder nicht angemeldet ist (Oberfläche und Kommandozeile).
pub const GH_HINT: &str = "Für Agent-Updates die GitHub CLI installieren und anmelden: \
                           winget install --id GitHub.cli -e, danach gh auth login";

const QUERY_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    Available(Release),
    GhMissing,
    NotLoggedIn,
    Failed(String),
}

/// GitHub CLI – nur am Standardort der systemweiten Installation (nur Admins dürfen dort ändern).
pub fn gh_exe() -> Option<PathBuf> {
    let p = sys::program_files().join(r"GitHub CLI\gh.exe");
    p.exists().then_some(p)
}

/// Antwort von `gh release view --json tagName,isDraft,isPrerelease`.
pub fn parse_release(json: &str) -> Option<Release> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        tag_name: String,
        #[serde(default)]
        is_draft: bool,
        #[serde(default)]
        is_prerelease: bool,
    }
    let raw: Raw = serde_json::from_str(json.trim()).ok()?;
    if raw.is_draft || raw.is_prerelease || raw.tag_name.trim().is_empty() {
        return None;
    }
    let tag = raw.tag_name.trim().to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    Some(Release { tag, version })
}

/// Ist `candidate` neuer als `current`? Ein Zusatz (`0.4.0-beta`) ist eine Vorabversion und
/// damit ÄLTER als dieselbe Nummer ohne Zusatz (wie bei SemVer).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let split = |v: &str| -> (String, Option<String>) {
        match v.split_once('-') {
            Some((n, s)) => (n.to_string(), Some(s.to_string())),
            None => (v.to_string(), None),
        }
    };
    let ((cn, cs), (un, us)) = (split(candidate), split(current));
    match compare_versions(&cn, &un) {
        Ordering::Equal => match (cs, us) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => compare_versions(&a, &b) == Ordering::Greater,
            _ => false,
        },
        ord => ord == Ordering::Greater,
    }
}

/// Prüfsummen-Datei `<hash>  update-agent.exe` (Groß-/Kleinschreibung, BOM, Zeilenende egal).
pub fn parse_sha256(text: &str) -> Option<String> {
    let mut parts = text.trim_start_matches('\u{feff}').split_whitespace();
    let hash = parts.next()?;
    // Nennt die Datei einen Namen, muss es unsere EXE sein ("*" = Binärmodus von sha256sum).
    if let Some(name) = parts.next() {
        if !name.trim_start_matches('*').eq_ignore_ascii_case("update-agent.exe") {
            return None;
        }
    }
    (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
}

/// Release-Notizen aus `gh release view --json body` (Zeilenenden vereinheitlicht, leer = `None`).
pub fn parse_notes(json: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        body: String,
    }
    let raw: Raw = serde_json::from_str(json.trim()).ok()?;
    let body = raw.body.replace("\r\n", "\n").trim().to_string();
    (!body.is_empty()).then_some(body)
}

/// Tag-Schreibweisen, unter denen ein Release zu einer Version liegen kann.
pub fn note_tags(version: &str) -> Vec<String> {
    vec![format!("v{version}"), version.to_string(), format!("V{version}")]
}

/// "Was ist neu" für eine Version – nur, wenn gh verfügbar und angemeldet ist.
pub fn release_notes(version: &str) -> Option<String> {
    gh_exe()?;
    note_tags(version).iter().find_map(|tag| {
        let out = gh(
            &["release", "view", tag, "--repo", REPO, "--json", "body"],
            QUERY_TIMEOUT,
        )
        .ok()?;
        out.status
            .success()
            .then(|| parse_notes(&String::from_utf8_lossy(&out.stdout)))
            .flatten()
    })
}

/// gh liest Konfiguration aus dem Benutzerprofil – daher nie mit Adminrechten starten.
pub fn refuse_elevated(admin: bool) -> Result<()> {
    if admin {
        bail!("Agent-Updates nur ohne Administratorrechte – bitte den Agenten normal starten.");
    }
    Ok(())
}

fn gh(args: &[&str], timeout: Duration) -> Result<Output> {
    let exe = gh_exe().context("GitHub CLI nicht gefunden")?;
    refuse_elevated(ps::is_admin())?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .creation_flags(CREATE_NO_WINDOW);
    sys::output(&mut cmd, timeout, "gh")
}

/// Gibt es eine neuere Agent-Version?
pub fn check() -> Check {
    if gh_exe().is_none() {
        return Check::GhMissing;
    }
    let out = match gh(
        &[
            "release",
            "view",
            "--repo",
            REPO,
            "--json",
            "tagName,isDraft,isPrerelease",
        ],
        QUERY_TIMEOUT,
    ) {
        Ok(o) => o,
        Err(e) => return Check::Failed(format!("{e:#}")),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("gh auth login") {
            return Check::NotLoggedIn;
        }
        return Check::Failed(err.trim().to_string());
    }
    match parse_release(&String::from_utf8_lossy(&out.stdout)) {
        Some(r) if is_newer(&r.version, installer::VERSION) => Check::Available(r),
        Some(_) => Check::UpToDate,
        None => Check::Failed("Unerwartete Antwort von GitHub".into()),
    }
}

/// Eine heruntergeladene, geprüfte neue Version.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub exe: PathBuf,
    /// Erwarteter SHA256 (aus dem Release) – wird vor der Installation im geschützten Ordner erneut geprüft.
    pub sha256: String,
}

/// SHA256 einer Datei (Kleinbuchstaben).
fn file_sha256(path: &Path) -> Result<String> {
    Ok(ps::run(&format!(
        "(Get-FileHash -LiteralPath '{}' -Algorithm SHA256).Hash",
        path.display().to_string().replace('\'', "''")
    ))?
    .trim()
    .to_ascii_lowercase())
}

/// Lädt EXE und Prüfsumme in einen frischen Temp-Ordner und prüft den Hash.
pub fn download(r: &Release) -> Result<Downloaded> {
    // Nicht vorhersagbarer Name und exklusiv angelegt (schlägt fehl, wenn es ihn schon gibt).
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("update-agent-selfupdate-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).context("Download-Ordner konnte nicht angelegt werden")?;
    let dir_arg = dir.display().to_string();
    let out = gh(
        &[
            "release",
            "download",
            &r.tag,
            "--repo",
            REPO,
            "--pattern",
            "update-agent.exe*",
            "--dir",
            &dir_arg,
            "--clobber",
        ],
        DOWNLOAD_TIMEOUT,
    )?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        bail!(
            "Download fehlgeschlagen: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let exe = dir.join("update-agent.exe");
    let verified = (|| -> Result<String> {
        let expected = std::fs::read_to_string(dir.join("update-agent.exe.sha256"))
            .ok()
            .and_then(|t| parse_sha256(&t))
            .context("Prüfsummen-Datei fehlt oder ist ungültig")?;
        if file_sha256(&exe)? != expected {
            bail!("Die heruntergeladene Datei ist beschädigt oder verändert – Update verworfen.");
        }
        Ok(expected)
    })();
    match verified {
        Ok(sha256) => Ok(Downloaded { exe, sha256 }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// Argumente für `install-verified` (ausgeführt von der installierten, geschützten Kopie).
pub fn verified_args(from: &Path, sha256: &str, opts: &Options) -> Vec<String> {
    let mut a = vec![
        "install-verified".to_string(),
        "--from".into(),
        from.display().to_string(),
        "--sha256".into(),
        sha256.to_string(),
    ];
    // Dieselben Optionen wie install-self (ohne den Befehlsnamen).
    a.extend(opts.to_args().into_iter().skip(1));
    a
}

/// Läuft mit Adminrechten in der INSTALLIERTEN Kopie: neue EXE in den geschützten Programmordner
/// kopieren, dort den Hash erneut prüfen und erst dann installieren. So hilft es nichts, die Datei
/// im Temp-Ordner zwischen Prüfung und UAC-Abfrage auszutauschen.
pub fn install_verified(from: &Path, sha256: &str, opts: &Options) -> Result<()> {
    if !sys::running_installed() {
        bail!("install-verified nur aus der installierten Version");
    }
    let staged = sys::install_dir().join("update-agent.new.exe");
    let _ = std::fs::remove_file(&staged);
    std::fs::copy(from, &staged).context("Neue Version konnte nicht bereitgestellt werden")?;
    let result = (|| -> Result<()> {
        if !file_sha256(&staged)?.eq_ignore_ascii_case(sha256) {
            bail!("Die neue Version ist beschädigt oder verändert – Update verworfen.");
        }
        installer::install_from(&staged, opts).map(|_| ())
    })();
    let _ = std::fs::remove_file(&staged);
    result
}

/// Installiert die geladene Version (UAC-Abfrage) mit den aktuellen Optionen und räumt danach auf.
/// Mit Adminrechten läuft die INSTALLIERTE Kopie (`install-verified`), nie die Datei aus dem Temp-Ordner.
pub fn install(d: &Downloaded) -> Result<()> {
    // Den aufrufenden Prozess (Fenster/CLI) nicht beenden – er startet danach die neue Version.
    // Benutzerbezogenes (Autostart) nicht im Admin-Teil – der könnte zu einem anderen Konto gehören.
    let opts = Options {
        keep_pid: Some(std::process::id()),
        skip_user: true,
        ..Options::current()
    };
    let result = installer::run_elevated_exe(&sys::installed_exe(), &verified_args(&d.exe, &d.sha256, &opts));
    if let Some(dir) = d.exe.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    match result? {
        0 => opts
            .apply_user_parts()
            .context("Autostart konnte nicht eingerichtet werden"),
        code => bail!("Installation der neuen Version fehlgeschlagen (Code {code}) – Details im Log."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_json() {
        let r = parse_release(r#"{"tagName":"v0.4.0","isDraft":false,"isPrerelease":false}"#).unwrap();
        assert_eq!((r.tag.as_str(), r.version.as_str()), ("v0.4.0", "0.4.0"));
        assert!(parse_release(r#"{"tagName":"v0.4.0","isDraft":true,"isPrerelease":false}"#).is_none());
        assert!(parse_release(r#"{"tagName":"v0.5.0-rc1","isDraft":false,"isPrerelease":true}"#).is_none());
        assert_eq!(
            parse_release(r#"{"tagName":"0.4.0","isDraft":false,"isPrerelease":false}"#)
                .unwrap()
                .version,
            "0.4.0"
        );
        assert!(parse_release("not json").is_none());
    }

    #[test]
    fn compares_versions_for_update() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("0.10.0", "0.9.1"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
    }

    #[test]
    fn parses_checksum_file() {
        let h = "a".repeat(64);
        assert_eq!(
            parse_sha256(&format!("{h}  update-agent.exe")).as_deref(),
            Some(h.as_str())
        );
        assert_eq!(
            parse_sha256(&format!("\u{feff}{}\r\n", h.to_uppercase())).as_deref(),
            Some(h.as_str())
        );
        assert_eq!(parse_sha256("zz  update-agent.exe"), None);
    }

    #[test]
    fn parses_release_notes() {
        assert_eq!(
            parse_notes(r###"{"body":"## Neu\r\n- Fehlergründe\r\n"}"###).as_deref(),
            Some("## Neu\n- Fehlergründe")
        );
        assert_eq!(parse_notes(r#"{"body":"   "}"#), None);
        assert_eq!(parse_notes("kaputt"), None);
    }

    #[test]
    fn gh_never_runs_elevated() {
        assert!(refuse_elevated(false).is_ok());
        let e = refuse_elevated(true).unwrap_err().to_string();
        assert!(e.contains("ohne Administratorrechte"), "{e}");
    }

    #[test]
    fn checksum_must_name_the_exe() {
        let h = "b".repeat(64);
        assert_eq!(
            parse_sha256(&format!("{h} *update-agent.exe")).as_deref(),
            Some(h.as_str())
        );
        assert_eq!(parse_sha256(&format!("{h}  anderes-programm.exe")), None);
    }

    #[test]
    fn uppercase_v_tag_is_understood() {
        let r = parse_release(r#"{"tagName":"V0.4.0","isDraft":false,"isPrerelease":false}"#).unwrap();
        assert_eq!(r.version, "0.4.0");
        assert!(!is_newer(&r.version, "0.4.0"));
    }

    #[test]
    fn notes_try_both_tag_spellings() {
        assert_eq!(note_tags("0.4.0"), vec!["v0.4.0", "0.4.0", "V0.4.0"]);
    }

    #[test]
    fn installed_copy_verifies_before_installing() {
        let opts = Options {
            autostart: true,
            start_menu: false,
            desktop: true,
            schedule: None,
            keep_pid: Some(42),
            skip_user: true,
        };
        let h = "c".repeat(64);
        assert_eq!(
            verified_args(Path::new(r"C:\Temp\x y\update-agent.exe"), &h, &opts),
            vec![
                "install-verified".to_string(),
                "--from".into(),
                r"C:\Temp\x y\update-agent.exe".into(),
                "--sha256".into(),
                h.clone(),
                "--autostart".into(),
                "--no-start-menu".into(),
                "--keep-pid".into(),
                "42".into(),
                "--skip-user".into(),
            ]
        );
    }

    #[test]
    fn prerelease_suffix_is_not_newer_than_final() {
        assert!(!is_newer("0.4.0-beta", "0.4.0")); // Vorabversion derselben Nummer: kein Update
        assert!(is_newer("0.4.0", "0.4.0-beta")); // fertige Version ersetzt die Vorabversion
        assert!(is_newer("0.5.0-beta", "0.4.0")); // höhere Nummer bleibt neuer
        assert!(!is_newer("0.4.0-beta.2", "0.4.0-beta.2"));
    }
}
