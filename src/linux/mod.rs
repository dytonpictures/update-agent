//! Update-Agent für Linux (zuerst Ubuntu) – Stufe 1: Kommandozeile und automatische Updates per
//! systemd-Timer. Quellen: apt, Snap und Flatpak, soweit vorhanden.
//!
//! Rechte wie unter Windows: Gesucht wird ohne Rootrechte. Installieren braucht root – entweder läuft
//! der Agent schon als root (sudo, systemd-Timer), oder die installierte, geschützte Datei startet sich
//! über `pkexec` neu (fragt nach dem Passwort). Der Root-Teil sucht selbst frisch und installiert nur,
//! was dort als veraltet bestätigt wird; Einstellungen liest er nur aus `/etc/update-agent/`.

mod apt;
mod flatpak;
mod proc;
mod snap;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

/// Ein Paket mit neuer Version.
#[derive(Debug, Clone, PartialEq)]
pub struct Pkg {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Parser)]
#[command(
    name = "update-agent",
    version = crate::VERSION,
    about = "Einfacher Update-Agent für Linux (apt, Snap, Flatpak)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Zeigt verfügbare Updates (Standard ohne Befehl)
    Check,
    /// Installiert verfügbare Updates (fragt nach dem Passwort, wenn Rootrechte nötig sind)
    Update {
        /// Ohne Rückfrage installieren
        #[arg(long, short = 'y')]
        yes: bool,
        /// Weniger Ausgabe (für den systemd-Timer)
        #[arg(long)]
        quiet: bool,
    },
    /// Intern: Root-Teil von `update` (wird über pkexec gestartet)
    #[command(hide = true)]
    ElevatedUpdate {
        #[arg(long)]
        apt: Vec<String>,
        #[arg(long)]
        snap: Vec<String>,
        #[arg(long)]
        flatpak: Vec<String>,
    },
}

// ---------------------------------------------------------------------------
// Einstellungen und Log
// ---------------------------------------------------------------------------

/// Einstellungen. Für den Root-Teil gilt nur `/etc/update-agent/config.json` (gehört root).
#[derive(Debug, Default, Deserialize)]
struct Config {
    /// Paket-IDs, die nie aktualisiert werden.
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    disable_snap: bool,
    #[serde(default)]
    disable_flatpak: bool,
}

const SYSTEM_CONFIG: &str = "/etc/update-agent/config.json";

impl Config {
    fn read(path: &std::path::Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(t) => serde_json::from_str(&t).with_context(|| format!("Ungültige Einstellungen: {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("{} nicht lesbar", path.display())),
        }
    }

    /// Einstellungen für diesen Lauf. Als Benutzer kommen die eigenen dazu – sie dürfen nur
    /// einschränken (mehr ausschließen, Quellen abschalten), nie etwas freigeben.
    fn load() -> Result<Self> {
        let mut cfg = Self::read(std::path::Path::new(SYSTEM_CONFIG))?;
        if !proc::is_root() {
            if let Some(path) = user_dir("XDG_CONFIG_HOME", ".config").map(|d| d.join("config.json")) {
                let user = Self::read(&path)?;
                cfg.exclude.extend(user.exclude);
                cfg.disable_snap |= user.disable_snap;
                cfg.disable_flatpak |= user.disable_flatpak;
            }
        }
        Ok(cfg)
    }

    fn is_excluded(&self, id: &str) -> bool {
        self.exclude.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}

/// `$XDG_…/update-agent` oder `~/<fallback>/update-agent`.
fn user_dir(xdg: &str, fallback: &str) -> Option<PathBuf> {
    let base = std::env::var_os(xdg)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))?;
    Some(base.join("update-agent"))
}

fn log_path() -> Option<PathBuf> {
    if proc::is_root() {
        Some(PathBuf::from("/var/log/update-agent.log"))
    } else {
        user_dir("XDG_STATE_HOME", ".local/state").map(|d| d.join("update-agent.log"))
    }
}

fn log(msg: &str) {
    let Some(path) = log_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1024 * 1024) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let _ = writeln!(f, "[{}] {msg}", utc_stamp(secs));
    }
}

/// `2026-12-20 14:03:05 UTC` aus Sekunden seit 1970 (ohne Zusatz-Bibliothek).
fn utc_stamp(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Tage → Datum (Algorithmus von H. Hinnant, „civil_from_days“).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---------------------------------------------------------------------------
// Suche
// ---------------------------------------------------------------------------

/// Gefundene Updates, nach Quelle.
#[derive(Debug, Default)]
struct Found {
    apt: Vec<Pkg>,
    snap: Vec<Pkg>,
    flatpak_system: Vec<Pkg>,
    flatpak_user: Vec<Pkg>,
}

impl Found {
    fn total(&self) -> usize {
        self.apt.len() + self.snap.len() + self.flatpak_system.len() + self.flatpak_user.len()
    }

    /// Ausgeschlossenes entfernen.
    fn without_excluded(mut self, cfg: &Config) -> Self {
        for list in [
            &mut self.apt,
            &mut self.snap,
            &mut self.flatpak_system,
            &mut self.flatpak_user,
        ] {
            list.retain(|p| !cfg.is_excluded(&p.id));
        }
        self
    }
}

fn search(cfg: &Config) -> Found {
    // Ein Fehler bei einer Quelle verhindert die anderen nicht.
    fn get(what: &str, r: Result<Vec<Pkg>>) -> Vec<Pkg> {
        r.unwrap_or_else(|e| {
            eprintln!("  Fehler bei {what}: {e:#}");
            log(&format!("FEHLER {what}: {e:#}"));
            Vec::new()
        })
    }
    let mut f = Found::default();
    if apt::available() {
        f.apt = get("apt", apt::list());
    }
    if snap::available() && !cfg.disable_snap {
        f.snap = get("Snap", snap::list());
    }
    if flatpak::available() && !cfg.disable_flatpak {
        f.flatpak_system = get("Flatpak", flatpak::list("--system"));
        if !proc::is_root() {
            f.flatpak_user = get("Flatpak (Benutzer)", flatpak::list("--user"));
        }
    }
    f.without_excluded(cfg)
}

fn print_list(title: &str, list: &[Pkg]) {
    if list.is_empty() {
        return;
    }
    println!("== {title} ({}) ==", list.len());
    for p in list {
        let from = if p.from.is_empty() { "?" } else { &p.from };
        println!("  {:<40} {from} → {}", p.id, p.to);
    }
    println!();
}

fn print_found(f: &Found) {
    print_list("apt (System)", &f.apt);
    print_list("Snap", &f.snap);
    print_list("Flatpak (System)", &f.flatpak_system);
    print_list("Flatpak (nur dieser Benutzer)", &f.flatpak_user);
    if f.total() == 0 {
        println!("Alles aktuell.");
    }
    if proc::reboot_required() {
        println!("!! Ein Neustart ist nötig, um Updates abzuschließen.");
    }
}

// ---------------------------------------------------------------------------
// Root-Teil
// ---------------------------------------------------------------------------

/// Was der Root-Teil installieren soll.
#[derive(Debug, Default, PartialEq)]
struct Selection {
    apt: Vec<String>,
    snap: Vec<String>,
    flatpak: Vec<String>,
}

impl Selection {
    fn is_empty(&self) -> bool {
        self.apt.is_empty() && self.snap.is_empty() && self.flatpak.is_empty()
    }

    fn from_found(f: &Found) -> Self {
        let ids = |l: &[Pkg]| l.iter().map(|p| p.id.clone()).collect();
        Self {
            apt: ids(&f.apt),
            snap: ids(&f.snap),
            flatpak: ids(&f.flatpak_system),
        }
    }

    /// Argumente für `elevated-update`.
    fn args(&self) -> Vec<String> {
        let mut a = vec!["elevated-update".to_string()];
        for (flag, list) in [
            ("--apt", &self.apt),
            ("--snap", &self.snap),
            ("--flatpak", &self.flatpak),
        ] {
            for id in list {
                a.push(flag.into());
                a.push(id.clone());
            }
        }
        a
    }
}

/// Nur, was angefragt UND frisch als veraltet bestätigt UND nicht ausgeschlossen ist.
fn confirmed(requested: &[String], fresh: &[Pkg], cfg: &Config) -> Vec<String> {
    requested
        .iter()
        .filter(|r| fresh.iter().any(|p| &p.id == *r) && !cfg.is_excluded(r))
        .cloned()
        .collect()
}

/// Installiert als root. `requested = None`: alles Gefundene (sudo, systemd-Timer).
fn root_update(requested: Option<&Selection>) -> Result<(usize, usize)> {
    if !proc::is_root() {
        bail!("Dieser Teil braucht Rootrechte");
    }
    // Nur die Einstellungen von root – nie aus dem Benutzerordner.
    let cfg = Config::read(std::path::Path::new(SYSTEM_CONFIG))?;
    let (mut ok, mut failed) = (0, 0);
    let mut step = |what: &str, names: Vec<String>, run: &dyn Fn(&[String]) -> Result<()>| {
        if names.is_empty() {
            return;
        }
        println!(">> {what}: {}", names.join(" "));
        match run(&names) {
            Ok(()) => {
                ok += names.len();
                log(&format!("OK      {what}: {}", names.join(" ")));
            }
            Err(e) => {
                failed += names.len();
                eprintln!("   Fehler: {e:#}");
                log(&format!("FEHLER  {what}: {e:#}"));
            }
        }
    };

    if apt::available() {
        if let Err(e) = apt::refresh() {
            eprintln!("   {e:#}");
            log(&format!("FEHLER  apt-get update: {e:#}"));
        }
        let fresh = apt::list().unwrap_or_default();
        let names = match requested {
            Some(r) => confirmed(&r.apt, &fresh, &cfg),
            None => fresh
                .iter()
                .filter(|p| !cfg.is_excluded(&p.id))
                .map(|p| p.id.clone())
                .collect(),
        };
        step("apt", names, &apt::upgrade);
    }
    if snap::available() && !cfg.disable_snap {
        let fresh = snap::list().unwrap_or_default();
        let names = match requested {
            Some(r) => confirmed(&r.snap, &fresh, &cfg),
            None => fresh
                .iter()
                .filter(|p| !cfg.is_excluded(&p.id))
                .map(|p| p.id.clone())
                .collect(),
        };
        step("Snap", names, &snap::refresh);
    }
    if flatpak::available() && !cfg.disable_flatpak {
        let fresh = flatpak::list("--system").unwrap_or_default();
        let names = match requested {
            Some(r) => confirmed(&r.flatpak, &fresh, &cfg),
            None => fresh
                .iter()
                .filter(|p| !cfg.is_excluded(&p.id))
                .map(|p| p.id.clone())
                .collect(),
        };
        step("Flatpak", names, &|n| flatpak::update("--system", n));
    }
    Ok((ok, failed))
}

// ---------------------------------------------------------------------------
// Befehle
// ---------------------------------------------------------------------------

fn confirm(question: &str) -> Result<bool> {
    print!("{question} [j/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "j" | "ja" | "y" | "yes"))
}

fn check() -> Result<bool> {
    let cfg = Config::load()?;
    println!("Suche Updates …\n");
    print_found(&search(&cfg));
    Ok(true)
}

fn update(yes: bool, quiet: bool) -> Result<bool> {
    let cfg = Config::load()?;
    if proc::is_root() && quiet {
        // systemd-Timer / sudo ohne Rückfrage: alles installieren, was root selbst findet.
        let (ok, failed) = root_update(None)?;
        log(&format!("Lauf fertig: {ok} erfolgreich, {failed} fehlgeschlagen"));
        return Ok(failed == 0);
    }
    println!("Suche Updates …\n");
    let found = search(&cfg);
    print_found(&found);
    if found.total() == 0 {
        return Ok(true);
    }
    if !yes && !confirm("Jetzt installieren?")? {
        return Ok(true);
    }
    let (mut ok, mut failed) = (0, 0);
    // Flatpaks nur für diesen Benutzer brauchen keine Rootrechte.
    let user_ids: Vec<String> = found.flatpak_user.iter().map(|p| p.id.clone()).collect();
    if !user_ids.is_empty() {
        println!(">> Flatpak (Benutzer): {}", user_ids.join(" "));
        match flatpak::update("--user", &user_ids) {
            Ok(()) => ok += user_ids.len(),
            Err(e) => {
                failed += user_ids.len();
                eprintln!("   Fehler: {e:#}");
            }
        }
    }
    let sel = Selection::from_found(&found);
    if !sel.is_empty() {
        if proc::is_root() {
            let (o, f) = root_update(Some(&sel))?;
            ok += o;
            failed += f;
        } else {
            let st = proc::run_as_root(&sel.args())?;
            if st.code() == Some(126) || st.code() == Some(127) {
                println!("Abgebrochen – es wurde nichts installiert.");
                return Ok(true);
            }
            if !st.success() {
                failed += 1;
            }
        }
    }
    println!("\nFertig: {ok} erfolgreich, {failed} fehlgeschlagen.");
    if proc::reboot_required() {
        println!("!! Ein Neustart ist nötig, um Updates abzuschließen.");
    }
    Ok(failed == 0)
}

fn run(cli: Cli) -> Result<bool> {
    match cli.cmd.unwrap_or(Cmd::Check) {
        Cmd::Check => check(),
        Cmd::Update { yes, quiet } => update(yes, quiet),
        Cmd::ElevatedUpdate { apt, snap, flatpak } => {
            let sel = Selection { apt, snap, flatpak };
            let (ok, failed) = root_update(Some(&sel))?;
            log(&format!("Root-Teil fertig: {ok} erfolgreich, {failed} fehlgeschlagen"));
            Ok(failed == 0)
        }
    }
}

pub fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("Fehler: {e:#}");
            log(&format!("FEHLER: {e:#}"));
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(id: &str) -> Pkg {
        Pkg {
            id: id.into(),
            name: id.into(),
            from: "1".into(),
            to: "2".into(),
        }
    }

    #[test]
    fn root_part_installs_only_confirmed_and_not_excluded() {
        let cfg = Config {
            exclude: vec!["Firefox".into()],
            ..Default::default()
        };
        let fresh = [pkg("bash"), pkg("firefox")];
        let req = ["bash".to_string(), "firefox".into(), "erfunden".into()];
        assert_eq!(confirmed(&req, &fresh, &cfg), vec!["bash".to_string()]);
    }

    #[test]
    fn builds_elevated_args() {
        let sel = Selection {
            apt: vec!["bash".into()],
            snap: vec![],
            flatpak: vec!["org.mozilla.firefox".into()],
        };
        assert_eq!(
            sel.args(),
            ["elevated-update", "--apt", "bash", "--flatpak", "org.mozilla.firefox"]
        );
        assert!(Selection::default().is_empty());
    }

    #[test]
    fn excludes_from_found() {
        let cfg = Config {
            exclude: vec!["bash".into()],
            ..Default::default()
        };
        let f = Found {
            apt: vec![pkg("bash"), pkg("curl")],
            ..Default::default()
        }
        .without_excluded(&cfg);
        assert_eq!(f.apt, vec![pkg("curl")]);
        assert_eq!(f.total(), 1);
    }

    #[test]
    fn formats_utc_stamp() {
        assert_eq!(utc_stamp(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc_stamp(1_797_725_339), "2026-12-20 00:08:59 UTC");
        assert_eq!(utc_stamp(951_782_400), "2000-02-29 00:00:00 UTC");
    }

    #[test]
    fn reads_config_with_defaults() {
        let c: Config = serde_json::from_str(r#"{"exclude":["vlc"]}"#).unwrap();
        assert!(c.is_excluded("VLC") && !c.disable_snap);
    }
}
