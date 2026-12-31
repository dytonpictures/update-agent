//! Update-Agent für Linux (zuerst Ubuntu): Fenster (`gui.rs`), Symbol im Infobereich (`tray.rs`),
//! Kommandozeile und automatische Updates per systemd-Timer. Quellen: apt, Snap und Flatpak, soweit vorhanden.
//!
//! Rechte wie unter Windows: Gesucht wird ohne Rootrechte. Installieren braucht root – entweder läuft
//! der Agent schon als root (sudo, systemd-Timer), oder die installierte, geschützte Datei startet sich
//! über `pkexec` neu (fragt nach dem Passwort). Der Root-Teil sucht selbst frisch und installiert nur,
//! was dort als veraltet bestätigt wird; Einstellungen liest er nur aus `/etc/update-agent/`.

mod agent;
mod fenster;
mod quellen;
pub(crate) mod system;
use crate::kern::ablauf::{self, Auswahl, Bericht, Ereignis, Ergebnis, Fund};
use crate::kern::ausschluss::Ausschluesse;
use crate::kern::quelle::Quelle;
use crate::kern::update::{QuellenName, Schluessel};

use agent::selfupdate;
use fenster::{gui, tray};
use quellen::{apt, flatpak, snap};
use system::proc;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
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
    /// Öffnet das Fenster (Standard ohne Befehl in einer grafischen Sitzung)
    Gui,
    /// Startet nur das Symbol im Infobereich (Autostart)
    Tray,
    /// Zeigt verfügbare Updates (Standard ohne Befehl ohne grafische Sitzung)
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
        /// Ergebnis als Zeile `UPDATE-AGENT-ERGEBNIS {json}` ausgeben (für Fenster und Tray)
        #[arg(long)]
        json: bool,
    },
    /// Update-Agent selbst aktualisieren (signiertes Update aus dem öffentlichen Release)
    SelfUpdate {
        /// Nur prüfen, nichts installieren
        #[arg(long)]
        check: bool,
    },
    /// Update-Kanal des Agenten anzeigen oder ändern: stable (Standard), beta oder early-access
    Channel {
        /// Neuer Kanal (ändern braucht Rootrechte)
        #[arg(value_parser = ["stable", "beta", "early-access"])]
        kanal: Option<String>,
    },
    /// Neue Versionen des Agenten bei den automatischen Updates ohne Rückfrage installieren (on, Standard)
    /// oder nicht (off) – gilt für alle, ändern braucht Rootrechte
    AgentAutoUpdate {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// Intern: Root-Teil des Selbst-Updates (über pkexec) – lädt und prüft das Manifest selbst
    #[command(hide = true)]
    InstallVerified,
    /// Intern: Programmsymbol als PNG schreiben (für das .deb-Paket)
    #[command(hide = true)]
    WriteIcon { path: PathBuf, size: u32 },
}

// ---------------------------------------------------------------------------
// Einstellungen und Log
// ---------------------------------------------------------------------------

/// Einstellungen. Für den Root-Teil gilt nur `/etc/update-agent/config.json` (gehört root).
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
struct Config {
    #[serde(default)]
    suche: crate::kern::suche::Regeln,
    /// Paket-IDs, die nie aktualisiert werden.
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    disable_snap: bool,
    #[serde(default)]
    disable_flatpak: bool,
    /// Der systemd-Timer installiert neue Versionen des Agenten nicht selbst (wie unter Windows).
    #[serde(default)]
    disable_agent_auto_update: bool,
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
            cfg.restrict_with(Self::load_user()?);
        }
        Ok(cfg)
    }

    /// Benutzer-Einstellungen anhängen – sie können nur einschränken.
    fn restrict_with(&mut self, user: Self) {
        self.exclude.extend(user.exclude);
        self.disable_snap |= user.disable_snap;
        self.disable_flatpak |= user.disable_flatpak;
        self.disable_agent_auto_update |= user.disable_agent_auto_update;
    }

    /// Eigene Einstellungen des Benutzers (Fenster): `~/.config/update-agent/config.json`.
    fn user_path() -> Option<PathBuf> {
        user_dir("XDG_CONFIG_HOME", ".config").map(|d| d.join("config.json"))
    }

    fn load_user() -> Result<Self> {
        match Self::user_path() {
            Some(p) => Self::read(&p),
            None => Ok(Self::default()),
        }
    }

    /// Atomar schreiben (erst Hilfsdatei, dann umbenennen).
    fn save_user(&self) -> Result<()> {
        let path = Self::user_path().context("Kein Benutzerordner (HOME fehlt)")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.neu");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Einstellungen für alle schreiben (`/etc/update-agent/config.json`, nur als root, atomar).
    fn save_system(&self) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        if !proc::is_root() {
            bail!("Diese Einstellung lässt sich nur mit Rootrechten ändern");
        }
        let path = std::path::Path::new(SYSTEM_CONFIG);
        std::fs::create_dir_all(path.parent().expect("hat einen Ordner"))?;
        let tmp = path.with_extension("json.neu");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
        std::fs::rename(&tmp, path)?;
        Ok(())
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
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > crate::kern::verlauf::grenze(&path)) {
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
#[derive(Debug, Default, Clone)]
struct Found {
    apt: Vec<Pkg>,
    snap: Vec<Pkg>,
    flatpak_system: Vec<Pkg>,
    flatpak_user: Vec<Pkg>,
    /// Fehler einzelner Quellen (die anderen wurden trotzdem gesucht).
    errors: Vec<String>,
}

impl Found {
    fn total(&self) -> usize {
        self.apt.len() + self.snap.len() + self.flatpak_system.len() + self.flatpak_user.len()
    }

    /// Den Fund des gemeinsamen Ablaufs nach Quelle ordnen.
    fn from_fund(fund: Fund) -> Self {
        let mut f = Self::default();
        for u in fund.updates {
            let ziel = match u.quelle {
                QuellenName::Apt => &mut f.apt,
                QuellenName::Snap => &mut f.snap,
                QuellenName::Flatpak => &mut f.flatpak_system,
                QuellenName::FlatpakBenutzer => &mut f.flatpak_user,
            };
            ziel.push(Pkg {
                id: u.id,
                name: u.name,
                from: u.von,
                to: u.auf,
            });
        }
        f.errors = fund
            .fehler
            .iter()
            .map(|(q, e)| format!("{}: {e}", q.anzeige()))
            .collect();
        f
    }
}

/// Die Quellen dieses Laufs: was installiert und nicht abgeschaltet ist. Flatpak-Apps nur für den
/// Benutzer gibt es für root nicht.
fn quellen(cfg: &Config) -> Vec<Box<dyn Quelle>> {
    let mut q: Vec<Box<dyn Quelle>> = Vec::new();
    if apt::available() {
        q.push(Box::new(apt::Apt));
    }
    if snap::available() && !cfg.disable_snap {
        q.push(Box::new(snap::Snap));
    }
    if flatpak::available() && !cfg.disable_flatpak {
        q.push(Box::new(flatpak::Flatpak::system()));
        if !proc::is_root() {
            q.push(Box::new(flatpak::Flatpak::benutzer()));
        }
    }
    q
}

fn refs(quellen: &[Box<dyn Quelle>]) -> Vec<&dyn Quelle> {
    quellen.iter().map(|q| q.as_ref()).collect()
}

fn search(cfg: &Config) -> Found {
    let quellen = quellen(cfg);
    // Ein Fehler bei einer Quelle verhindert die anderen nicht.
    let fund = ablauf::suchen(&refs(&quellen), &Ausschluesse(&cfg.exclude));
    for (quelle, e) in &fund.fehler {
        log(&format!("FEHLER {}: {e}", quelle.anzeige()));
    }
    Found::from_fund(fund)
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
    for e in &f.errors {
        eprintln!("  Fehler bei {e}");
    }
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
#[derive(Debug, Default, Clone, PartialEq)]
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

    /// Argumente für `elevated-update` (mit `json` für Fenster und Tray).
    fn args(&self, json: bool) -> Vec<String> {
        let mut a = vec!["elevated-update".to_string()];
        if json {
            a.push("--json".into());
        }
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

/// Ergebnis eines Installationslaufs, je Paket-ID.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct RootResult {
    done: Vec<String>,
    /// (Paket-ID, Grund)
    failed: Vec<(String, String)>,
}

impl RootResult {
    fn merge(&mut self, other: RootResult) {
        self.done.extend(other.done);
        self.failed.extend(other.failed);
    }
}

impl From<Bericht> for RootResult {
    fn from(bericht: Bericht) -> Self {
        let mut r = Self::default();
        for (schluessel, ergebnis) in bericht.0 {
            match ergebnis {
                Ergebnis::Fertig => r.done.push(schluessel.id),
                Ergebnis::Fehlgeschlagen(grund) => r.failed.push((schluessel.id, grund)),
            }
        }
        r
    }
}

/// Anfang der Ergebniszeile des Root-Teils.
const RESULT_PREFIX: &str = "UPDATE-AGENT-ERGEBNIS ";

/// Ergebniszeile aus der Ausgabe des Root-Teils lesen (die letzte zählt).
fn parse_result(stdout: &str) -> Option<RootResult> {
    stdout
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(RESULT_PREFIX))
        .and_then(|j| serde_json::from_str(j).ok())
}

/// Meldungen der Installation auf die Konsole und ins Protokoll schreiben.
fn melden_ausgabe(e: Ereignis) {
    match e {
        Ereignis::Beginn(quelle, ids) => println!(">> {}: {}", quelle.anzeige(), ids.join(" ")),
        Ereignis::Ende(quelle, ergebnisse) => {
            let was = quelle.anzeige();
            let fertig: Vec<&str> = ergebnisse
                .iter()
                .filter(|(_, e)| *e == Ergebnis::Fertig)
                .map(|(id, _)| id.as_str())
                .collect();
            if !fertig.is_empty() {
                log(&format!("OK      {was}: {}", fertig.join(" ")));
            }
            for (id, e) in ergebnisse {
                if let Ergebnis::Fehlgeschlagen(grund) = e {
                    eprintln!("   Fehler bei {id}: {grund}");
                    log(&format!("FEHLER  {was} {id}: {grund}"));
                }
            }
        }
    }
}

/// Diese Updates über den gemeinsamen Ablauf installieren (Ausgabe und Protokoll wie immer).
fn installieren(quellen: &[&dyn Quelle], auswahl: &Auswahl) -> RootResult {
    ablauf::installieren(quellen, auswahl, &melden_ausgabe).into()
}

/// Flatpak-Apps nur für diesen Benutzer installieren (ohne Rootrechte).
fn install_user_flatpak(ids: Vec<String>) -> RootResult {
    let auswahl = Auswahl(
        ids.into_iter()
            .map(|id| Schluessel {
                quelle: QuellenName::FlatpakBenutzer,
                id,
            })
            .collect(),
    );
    installieren(&[&flatpak::Flatpak::benutzer()], &auswahl)
}

/// Installiert als root. `requested = None`: alles Gefundene (sudo, systemd-Timer).
fn root_update(requested: Option<&Selection>) -> Result<RootResult> {
    if !proc::is_root() {
        bail!("Dieser Teil braucht Rootrechte");
    }
    // Nur die Einstellungen von root – nie aus dem Benutzerordner.
    let cfg = Config::read(std::path::Path::new(SYSTEM_CONFIG))?;
    if apt::available() {
        if let Err(e) = apt::refresh() {
            eprintln!("   {e:#}");
            log(&format!("FEHLER  apt-get update: {e:#}"));
        }
    }
    // Frisch suchen; Fehler einer Quelle bleiben hier wie bisher stumm (dann gibt es dort nichts zu installieren).
    let quellen = quellen(&cfg);
    let quellen = refs(&quellen);
    let fund = Found::from_fund(ablauf::suchen(&quellen, &Ausschluesse(&cfg.exclude)));
    let mut auswahl = Vec::new();
    for (quelle, fresh, angefragt) in [
        (QuellenName::Apt, &fund.apt, requested.map(|r| &r.apt)),
        (QuellenName::Snap, &fund.snap, requested.map(|r| &r.snap)),
        (
            QuellenName::Flatpak,
            &fund.flatpak_system,
            requested.map(|r| &r.flatpak),
        ),
    ] {
        let ids = match angefragt {
            Some(r) => confirmed(r, fresh, &cfg),
            None => fresh.iter().map(|p| p.id.clone()).collect(),
        };
        auswahl.extend(ids.into_iter().map(|id| Schluessel { quelle, id }));
    }
    Ok(installieren(&quellen, &Auswahl(auswahl)))
}

/// Was im Fenster oder Tray zur Installation ausgewählt ist.
#[derive(Debug, Default, Clone)]
struct Request {
    /// Für den Root-Teil (apt, Snap, System-Flatpaks)
    root: Selection,
    /// Flatpaks nur für diesen Benutzer (ohne Rootrechte)
    user_flatpak: Vec<String>,
}

impl Request {
    fn from_found(f: &Found) -> Self {
        Self {
            root: Selection::from_found(f),
            user_flatpak: f.flatpak_user.iter().map(|p| p.id.clone()).collect(),
        }
    }

    fn len(&self) -> usize {
        self.root.apt.len() + self.root.snap.len() + self.root.flatpak.len() + self.user_flatpak.len()
    }
}

/// Ausgang einer Installation aus Fenster oder Tray.
#[derive(Debug, Default)]
struct Outcome {
    result: RootResult,
    /// Die Passwortabfrage wurde abgebrochen – System-Updates wurden nicht installiert.
    cancelled: bool,
}

/// Installiert eine Auswahl ohne Rootrechte: Benutzer-Flatpaks direkt, alles andere über `pkexec`
/// (grafische Passwortabfrage). `status` meldet, was gerade passiert. Hält die gemeinsame Sperre,
/// damit Fenster und Tray nie gleichzeitig installieren.
fn install(req: &Request, status: &dyn Fn(&str)) -> Result<Outcome> {
    let _lock = proc::Lock::try_acquire(WORK_LOCK).context("Es läuft schon eine Installation")?;
    let mut out = Outcome::default();
    if !req.user_flatpak.is_empty() {
        status("Flatpak-Apps werden aktualisiert …");
        out.result.merge(install_user_flatpak(req.user_flatpak.clone()));
    }
    if !req.root.is_empty() {
        status("Bitte das Passwort eingeben – danach werden die System-Updates installiert …");
        let o = proc::run_as_root_captured(&req.root.args(true))?;
        if proc::root_cancelled(&o.status) {
            out.cancelled = true;
            return Ok(out);
        }
        match parse_result(&String::from_utf8_lossy(&o.stdout)) {
            Some(r) => out.result.merge(r),
            None => {
                let err = String::from_utf8_lossy(&o.stderr);
                let reason = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("unbekannter Fehler");
                bail!("Die System-Updates konnten nicht installiert werden: {}", reason.trim());
            }
        }
    }
    Ok(out)
}

/// Gemeinsame Sperre für Installationen aus Fenster und Tray.
const WORK_LOCK: &str = "arbeit.lock";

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
        let r = root_update(None)?;
        log(&format!(
            "Lauf fertig: {} erfolgreich, {} fehlgeschlagen",
            r.done.len(),
            r.failed.len()
        ));
        // Wie der geplante Task unter Windows: neue Version des Agenten ohne Rückfrage, außer abgeschaltet.
        if !cfg.disable_agent_auto_update && matches!(selfupdate::check(), selfupdate::Check::Available(_)) {
            if let Err(e) = selfupdate::install_as_root() {
                log(&format!("FEHLER  Selbst-Update: {e:#}"));
            }
        }
        return Ok(r.failed.is_empty());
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
    let mut result = RootResult::default();
    // Flatpaks nur für diesen Benutzer brauchen keine Rootrechte.
    let user_ids: Vec<String> = found.flatpak_user.iter().map(|p| p.id.clone()).collect();
    result.merge(install_user_flatpak(user_ids));
    let sel = Selection::from_found(&found);
    if !sel.is_empty() {
        if proc::is_root() {
            result.merge(root_update(Some(&sel))?);
        } else {
            // Ausgabe live zeigen und dabei die Ergebniszeile des Root-Teils mitlesen.
            let (st, stdout) = proc::run_as_root_streamed(&sel.args(true), RESULT_PREFIX)?;
            if proc::root_cancelled(&st) {
                println!("Abgebrochen – es wurde nichts installiert.");
                return Ok(true);
            }
            match parse_result(&stdout) {
                Some(r) => result.merge(r),
                None => bail!("Die System-Updates konnten nicht installiert werden ({st})"),
            }
        }
    }
    let (ok, failed) = (result.done.len(), result.failed.len());
    println!("\nFertig: {ok} erfolgreich, {failed} fehlgeschlagen.");
    if proc::reboot_required() {
        println!("!! Ein Neustart ist nötig, um Updates abzuschließen.");
    }
    Ok(failed == 0)
}

fn self_update(check_only: bool) -> Result<bool> {
    if proc::is_root() && !check_only {
        match selfupdate::install_as_root()? {
            Some(v) => println!("Der Update-Agent wurde auf Version {v} aktualisiert."),
            None => println!("Der Update-Agent ist aktuell ({}).", crate::VERSION),
        }
        return Ok(true);
    }
    match selfupdate::check() {
        selfupdate::Check::UpToDate => println!("Der Update-Agent ist aktuell ({}).", crate::VERSION),
        selfupdate::Check::OhneManifest => println!("{}", selfupdate::OHNE_MANIFEST),
        selfupdate::Check::NotConfigured => println!("{}", crate::kern::ota::NOT_CONFIGURED),
        selfupdate::Check::Failed(e) => bail!("Suche nach einer neuen Version fehlgeschlagen: {e}"),
        selfupdate::Check::Available(v) => {
            println!("Neue Version des Update-Agents: {} → {v}", crate::VERSION);
            if check_only {
                return Ok(true);
            }
            let (st, _) = proc::run_as_root_streamed(&["install-verified".to_string()], RESULT_PREFIX)?;
            if proc::root_cancelled(&st) {
                println!("Abgebrochen – es wurde nichts installiert.");
                return Ok(true);
            }
            return Ok(st.success());
        }
    }
    Ok(true)
}

/// Läuft eine grafische Sitzung (dann öffnet der Start ohne Befehl das Fenster)?
fn graphical_session() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|x| !x.is_empty()))
}

fn run(cli: Cli) -> Result<bool> {
    let default = if graphical_session() && !proc::is_root() {
        Cmd::Gui
    } else {
        Cmd::Check
    };
    match cli.cmd.unwrap_or(default) {
        Cmd::Gui => gui::run().map(|()| true),
        Cmd::Tray => tray::run().map(|()| true),
        Cmd::Check => check(),
        Cmd::Update { yes, quiet } => update(yes, quiet),
        Cmd::ElevatedUpdate {
            apt,
            snap,
            flatpak,
            json,
        } => {
            let sel = Selection { apt, snap, flatpak };
            let r = root_update(Some(&sel))?;
            log(&format!(
                "Root-Teil fertig: {} erfolgreich, {} fehlgeschlagen",
                r.done.len(),
                r.failed.len()
            ));
            if json {
                println!("{RESULT_PREFIX}{}", serde_json::to_string(&r)?);
            }
            Ok(r.failed.is_empty())
        }
        Cmd::SelfUpdate { check } => self_update(check),
        Cmd::Channel { kanal } => {
            if let Some(k) = kanal {
                selfupdate::set_channel(crate::kern::kanal::Kanal::aus_name(&k).context("Unbekannter Kanal")?)?;
                log(&format!("Update-Kanal: {k}"));
            }
            println!("Update-Kanal: {}", selfupdate::channel().name());
            Ok(true)
        }
        Cmd::AgentAutoUpdate { state } => {
            let mut c = Config::read(std::path::Path::new(SYSTEM_CONFIG))?;
            c.disable_agent_auto_update = state == "off";
            c.save_system()?;
            log(&format!("Agent automatisch aktualisieren: {state}"));
            println!("Update-Agent automatisch aktualisieren: {state}");
            Ok(true)
        }
        Cmd::InstallVerified => {
            match selfupdate::mit_fortschritt(|f| {
                let prozent = f.geladen.saturating_mul(100) / f.gesamt.max(1);
                if f.geladen == f.gesamt {
                    println!("Update-Agent · Prüfe und installiere Paket …");
                } else {
                    println!(
                        "Update-Agent · Download {prozent} % · {} KiB/s · Versuch {}",
                        f.bytes_pro_sekunde / 1024,
                        f.versuch
                    );
                }
            })? {
                Some(v) => println!("Der Update-Agent wurde auf Version {v} aktualisiert."),
                None => println!("Der Update-Agent ist schon aktuell ({}).", crate::VERSION),
            }
            Ok(true)
        }
        Cmd::WriteIcon { path, size } => {
            let size = size.clamp(16, 512);
            std::fs::write(
                &path,
                crate::kern::icon::png_rgba(size, size, &crate::kern::icon::rgba(size, false)),
            )
            .with_context(|| format!("{} nicht schreibbar", path.display()))?;
            Ok(true)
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
            sel.args(false),
            ["elevated-update", "--apt", "bash", "--flatpak", "org.mozilla.firefox"]
        );
        assert_eq!(sel.args(true)[..2], ["elevated-update", "--json"]);
        assert!(Selection::default().is_empty());
    }

    #[test]
    fn found_sorts_the_fund_by_source() {
        let update = |quelle, id: &str| crate::kern::update::Update {
            quelle,
            id: id.into(),
            name: id.into(),
            von: "1".into(),
            auf: "2".into(),
        };
        let fund = Fund {
            updates: vec![
                update(QuellenName::Snap, "firefox"),
                update(QuellenName::Apt, "bash"),
                update(QuellenName::FlatpakBenutzer, "org.gimp.GIMP"),
            ],
            fehler: vec![(QuellenName::Flatpak, "Netz weg".into())],
        };
        let f = Found::from_fund(fund);
        assert_eq!(f.apt, vec![pkg("bash")]);
        assert_eq!(f.snap, vec![pkg("firefox")]);
        assert_eq!(f.flatpak_user, vec![pkg("org.gimp.GIMP")]);
        assert!(f.flatpak_system.is_empty());
        assert_eq!(f.errors, ["Flatpak: Netz weg"]);
        assert_eq!(f.total(), 3);
    }

    #[test]
    fn root_result_from_report() {
        let s = |id: &str| Schluessel {
            quelle: QuellenName::Apt,
            id: id.into(),
        };
        let bericht = Bericht(vec![
            (s("bash"), Ergebnis::Fertig),
            (s("curl"), Ergebnis::Fehlgeschlagen("Netz weg".into())),
        ]);
        let r = RootResult::from(bericht);
        assert_eq!(r.done, ["bash"]);
        assert_eq!(r.failed, [("curl".to_string(), "Netz weg".to_string())]);
    }

    #[test]
    fn reads_last_result_line() {
        let r = RootResult {
            done: vec!["bash".into()],
            failed: vec![("curl".into(), "Netz weg".into())],
        };
        let text = format!(
            "Lese Paketlisten …\n{RESULT_PREFIX}{{\"done\":[],\"failed\":[]}}\n>> apt: bash\n{RESULT_PREFIX}{}\n",
            serde_json::to_string(&r).unwrap()
        );
        assert_eq!(parse_result(&text), Some(r));
        assert_eq!(parse_result("nur Text\nohne Ergebnis"), None);
        assert_eq!(parse_result(&format!("{RESULT_PREFIX}kaputt")), None);
    }

    #[test]
    fn user_settings_only_restrict() {
        let mut sys = Config {
            exclude: vec!["vlc".into()],
            ..Default::default()
        };
        sys.restrict_with(Config {
            exclude: vec!["gimp".into()],
            disable_snap: true,
            disable_agent_auto_update: true,
            ..Default::default()
        });
        assert!(sys.is_excluded("vlc") && sys.is_excluded("gimp") && sys.disable_snap);
        assert!(sys.disable_agent_auto_update);
        // Ein Benutzer kann eine vom System abgeschaltete Quelle nicht wieder einschalten.
        let mut sys = Config {
            disable_flatpak: true,
            disable_agent_auto_update: true,
            ..Default::default()
        };
        sys.restrict_with(Config::default());
        assert!(sys.disable_flatpak && sys.disable_agent_auto_update);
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
