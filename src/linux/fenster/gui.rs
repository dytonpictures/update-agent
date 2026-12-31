//! Fenster unter Linux (egui/eframe) – gleicher Aufbau wie unter Windows: Navigation links,
//! Update-Liste mit Häkchen, Verlauf, Einstellungen.
//!
//! Das Fenster läuft ohne Rootrechte. System-Updates (apt, Snap, Flatpak für alle) installiert der
//! Root-Teil über `pkexec` – polkit fragt dann im eigenen Fenster nach dem Passwort.

use crate::kern::text::count;
use crate::linux::agent::autostart;
use crate::linux::agent::selfupdate;
use crate::linux::fenster::tray;
use crate::linux::install;
use crate::linux::log_path;
use crate::linux::search;
use crate::linux::system::proc;
use crate::linux::Config;
use crate::linux::Found;
use crate::linux::Pkg;
use crate::linux::Request;
use crate::linux::Selection;
use crate::linux::SYSTEM_CONFIG;
use anyhow::Result;
use eframe::egui::{self, Color32, RichText};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

const TITLE: &str = "Update-Agent";
const GREEN: Color32 = Color32::from_rgb(60, 160, 90);
const ORANGE: Color32 = Color32::from_rgb(230, 140, 20);
const BLUE: Color32 = Color32::from_rgb(30, 136, 229);
/// Sperre und Socket: nur ein Fenster je Benutzer; ein zweiter Start holt es nach vorn.
const WINDOW_LOCK: &str = "fenster.lock";
const WINDOW_SOCKET: &str = "fenster.sock";
const TIMER: &str = "update-agent.timer";
const PROJECT_URL: &str = "https://github.com/dytonpictures/update-agent";
/// Nach einem Update des Agenten: Fenster schließen und mit der neuen Datei neu öffnen.
static RESTART: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Einzelinstanz
// ---------------------------------------------------------------------------

/// Offenes Fenster nach vorn holen. `false`, wenn keins offen ist.
pub fn show_existing() -> bool {
    proc::Lock::is_held(WINDOW_LOCK) && signal_existing()
}

fn signal_existing() -> bool {
    let Some(path) = proc::runtime_dir().map(|d| d.join(WINDOW_SOCKET)) else {
        return false;
    };
    std::os::unix::net::UnixStream::connect(path)
        .and_then(|mut c| c.write_all(b"zeigen"))
        .is_ok()
}

/// Wartet auf „zeigen“ von einem zweiten Start und holt das Fenster nach vorn.
fn listen_for_show(ctx: egui::Context) {
    let Some(path) = proc::runtime_dir().map(|d| d.join(WINDOW_SOCKET)) else {
        return;
    };
    // Ein alter Socket (Absturz) ist harmlos – wir halten die Sperre, also gehört er niemandem mehr.
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
        return;
    };
    thread::spawn(move || {
        for mut conn in listener.incoming().flatten() {
            let mut buf = [0u8; 16];
            let n = conn.read(&mut buf).unwrap_or(0);
            if &buf[..n] == b"zeigen" {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Zustand
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Source {
    Apt,
    Snap,
    Flatpak,
    FlatpakUser,
}

impl Source {
    const ALL: [Source; 4] = [Source::Apt, Source::Snap, Source::Flatpak, Source::FlatpakUser];

    fn title(self) -> &'static str {
        match self {
            Source::Apt => "System (apt)",
            Source::Snap => "Snap",
            Source::Flatpak => "Flatpak (für alle Benutzer)",
            Source::FlatpakUser => "Flatpak (nur für dich)",
        }
    }

    /// Fragt diese Quelle nach dem Passwort?
    fn needs_root(self) -> bool {
        self != Source::FlatpakUser
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum RowState {
    Idle,
    Running,
    Ok,
    Failed,
}

#[derive(Debug)]
struct Row {
    pkg: Pkg,
    source: Source,
    selected: bool,
    state: RowState,
    error: Option<String>,
}

#[derive(Default)]
struct Shared {
    busy: Option<String>,
    searched: bool,
    rows: Vec<Row>,
    /// Fehler der letzten Suche (je Quelle).
    errors: Vec<String>,
    log: Vec<String>,
    last_search: Option<String>,
    reboot: bool,
    /// Neue Version des Agenten (Nummer), wenn es eine gibt.
    agent_update: Option<String>,
    agent_fehler: bool,
    agent_status: Option<String>,
    /// Das Programm wurde ersetzt – neu starten, sobald nichts mehr läuft.
    restart: bool,
    /// Einstellungen des Agenten-Updates (gelten für alle, liegen unter /etc).
    agent_auto: bool,
    kanal: crate::kern::kanal::Kanal,
    /// Automatische Updates: 0 = unbekannt, 1 = aus, 2 = an, 3 = nicht eingerichtet (Timer fehlt).
    timer: Arc<AtomicU8>,
}

const TIMER_UNKNOWN: u8 = 0;
const TIMER_OFF: u8 = 1;
const TIMER_ON: u8 = 2;
const TIMER_MISSING: u8 = 3;

type State = Arc<Mutex<Shared>>;

fn lock(s: &State) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        #[cfg(not(test))]
        crate::linux::log(&msg);
        self.log.push(format!("{}  {msg}", proc::local_time_hm()));
        if self.log.len() > 500 {
            self.log.drain(..100);
        }
    }

    fn pending(&self) -> usize {
        self.rows.iter().filter(|r| r.state != RowState::Ok).count()
    }
}

/// Neue Zeilen nach einer Suche. Was der Nutzer abgehakt hatte, bleibt abgehakt.
fn rows_after_search(found: &Found, old: &[Row]) -> Vec<Row> {
    let lists = [
        (Source::Apt, &found.apt),
        (Source::Snap, &found.snap),
        (Source::Flatpak, &found.flatpak_system),
        (Source::FlatpakUser, &found.flatpak_user),
    ];
    lists
        .into_iter()
        .flat_map(|(source, list)| {
            list.iter().map(move |p| {
                let was = old.iter().find(|r| r.source == source && r.pkg.id == p.id);
                Row {
                    pkg: p.clone(),
                    source,
                    selected: was.is_none_or(|r| r.selected),
                    state: RowState::Idle,
                    error: None,
                }
            })
        })
        .collect()
}

/// Auswahl für die Installation: angehakt und noch nicht erledigt.
fn request_from(rows: &[Row]) -> Request {
    let mut req = Request {
        root: Selection::default(),
        user_flatpak: Vec::new(),
    };
    for r in rows.iter().filter(|r| r.selected && r.state != RowState::Ok) {
        let id = r.pkg.id.clone();
        match r.source {
            Source::Apt => req.root.apt.push(id),
            Source::Snap => req.root.snap.push(id),
            Source::Flatpak => req.root.flatpak.push(id),
            Source::FlatpakUser => req.user_flatpak.push(id),
        }
    }
    req
}

/// Ergebnis einer Installation in die Liste übernehmen. Gibt (erledigt, fehlgeschlagen) zurück.
fn apply_outcome(g: &mut Shared, outcome: Result<crate::linux::Outcome, String>) -> (usize, usize) {
    let (mut ok, mut failed) = (0, 0);
    match outcome {
        Ok(o) => {
            for r in g.rows.iter_mut().filter(|r| r.state == RowState::Running) {
                if o.result.done.contains(&r.pkg.id) {
                    r.state = RowState::Ok;
                    r.error = None;
                    ok += 1;
                } else if let Some((_, why)) = o.result.failed.iter().find(|(id, _)| *id == r.pkg.id) {
                    r.state = RowState::Failed;
                    r.error = Some(why.clone());
                    failed += 1;
                } else {
                    // Nicht dabei: abgebrochen oder vom Root-Teil nicht bestätigt (inzwischen aktuell).
                    r.state = RowState::Idle;
                }
            }
            if o.cancelled {
                g.log("Passwortabfrage abgebrochen – die System-Updates wurden nicht installiert.");
            }
        }
        Err(e) => {
            for r in g.rows.iter_mut().filter(|r| r.state == RowState::Running) {
                r.state = RowState::Failed;
                r.error = Some(e.clone());
                failed += 1;
            }
            g.log(format!("Fehler: {e}"));
        }
    }
    let names: Vec<String> = g
        .rows
        .iter()
        .filter(|r| r.state == RowState::Failed)
        .filter_map(|r| r.error.as_ref().map(|e| format!("{}: {e}", r.pkg.id)))
        .collect();
    for n in names.into_iter().take(20) {
        g.log(format!("Nicht geklappt – {n}"));
    }
    (ok, failed)
}

// ---------------------------------------------------------------------------
// Aufgaben im Hintergrund
// ---------------------------------------------------------------------------

/// Startet eine Aufgabe im Hintergrund – nur, wenn gerade keine läuft.
fn start_job(
    s: &State,
    ctx: &egui::Context,
    msg: &str,
    job: impl FnOnce(&State, &egui::Context) + Send + 'static,
) -> bool {
    {
        let mut g = lock(s);
        if g.busy.is_some() {
            return false;
        }
        g.busy = Some(msg.to_string());
    }
    let (s, ctx) = (s.clone(), ctx.clone());
    thread::spawn(move || {
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&s, &ctx))).is_err();
        let mut g = lock(&s);
        if crashed {
            g.log("Unerwarteter Fehler – bitte erneut versuchen.");
        }
        g.busy = None;
        drop(g);
        ctx.request_repaint();
    });
    true
}

fn search_job(s: &State, ctx: &egui::Context) {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            lock(s).log(format!("Fehler in den Einstellungen: {e:#}"));
            return;
        }
    };
    let found = search(&cfg);
    tray::suche_beendet();
    let mut g = lock(s);
    g.rows = rows_after_search(&found, &g.rows);
    g.errors = found.errors.clone();
    for e in &found.errors {
        let e = e.clone();
        g.log(format!("Fehler bei der Suche – {e}"));
    }
    g.searched = true;
    g.last_search = Some(proc::local_time_hm());
    g.reboot = proc::reboot_required();
    let total = found.total();
    g.log(if total == 0 && !found.errors.is_empty() {
        "Suche unvollständig.".into()
    } else if total == 0 {
        "Alles aktuell.".to_string()
    } else {
        format!("{} gefunden.", count(total, "Update"))
    });
    drop(g);
    agent_pruefen(s, ctx);
}

fn agent_pruefen(s: &State, ctx: &egui::Context) {
    let ergebnis = selfupdate::check();
    let mut g = lock(s);
    g.kanal = selfupdate::channel();
    g.agent_fehler = matches!(ergebnis, selfupdate::Check::Failed(_));
    g.agent_status = match &ergebnis {
        selfupdate::Check::UpToDate => Some("Der Agent ist aktuell.".into()),
        selfupdate::Check::OhneManifest => Some(selfupdate::OHNE_MANIFEST.into()),
        selfupdate::Check::NotConfigured => Some("Selbst-Update ist in diesem Build nicht eingerichtet.".into()),
        _ => None,
    };
    let agent = match ergebnis {
        selfupdate::Check::Available(v) => Some(v),
        selfupdate::Check::Failed(e) => {
            g.log(format!("Agent-Update konnte nicht geprüft werden: {e}"));
            None
        }
        _ => None,
    };
    if agent.is_some() && g.agent_update != agent {
        g.log(format!(
            "Neue Version des Update-Agents: {}",
            agent.as_deref().unwrap_or_default()
        ));
    }
    g.agent_update = agent;
    // Hat der automatische Lauf den Agenten inzwischen aktualisiert? Dann neu starten.
    g.restart |= selfupdate::replaced_on_disk();
    drop(g);
    ctx.request_repaint();
}

/// Agent über den Root-Teil aktualisieren (polkit fragt nach dem Passwort).
fn agent_update_job(s: &State, ctx: &egui::Context) {
    let state = s.clone();
    let fenster = ctx.clone();
    let msg = match proc::agent_mit_fortschritt(move |text| {
        lock(&state).busy = Some(text);
        fenster.request_repaint();
    }) {
        Ok(o) if proc::root_cancelled(&o.status) => {
            "Abgebrochen – der Update-Agent wurde nicht aktualisiert.".to_string()
        }
        Ok(o) if o.status.success() => {
            let mut g = lock(s);
            g.agent_update = None;
            g.restart = selfupdate::replaced_on_disk();
            if g.restart {
                "Der Update-Agent wurde aktualisiert und startet gleich neu.".to_string()
            } else {
                "Keine neue Version zur Installation verfügbar.".to_string()
            }
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let reason = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("unbekannter Fehler");
            format!("Der Update-Agent konnte nicht aktualisiert werden: {}", reason.trim())
        }
        Err(e) => format!("Der Update-Agent konnte nicht aktualisiert werden: {e:#}"),
    };
    lock(s).log(msg);
    ctx.request_repaint();
}

fn install_job(s: &State, ctx: &egui::Context) {
    let req = {
        let mut g = lock(s);
        let req = request_from(&g.rows);
        for r in g.rows.iter_mut().filter(|r| r.selected && r.state != RowState::Ok) {
            r.state = RowState::Running;
            r.error = None;
        }
        req
    };
    if req.len() == 0 {
        return;
    }
    lock(s).log(format!("Installiere {} …", count(req.len(), "Update")));
    let status = |msg: &str| {
        lock(s).busy = Some(msg.to_string());
        ctx.request_repaint();
    };
    let outcome = install(&req, &status).map_err(|e| format!("{e:#}"));
    // Dem Tray sagen, dass er neu suchen soll (er zeigt sonst noch die alte Anzahl).
    if let Some(dir) = proc::runtime_dir() {
        let _ = std::fs::write(dir.join(tray::CHANGED_STAMP), b"");
    }
    let mut g = lock(s);
    let (ok, failed) = apply_outcome(&mut g, outcome);
    g.reboot = proc::reboot_required();
    g.log(match failed {
        0 => format!("Fertig: {} installiert.", count(ok, "Update")),
        _ => format!("Fertig: {} installiert, {failed} nicht geklappt.", count(ok, "Update")),
    });
    drop(g);
    ctx.request_repaint();
}

/// Status der automatischen Updates (systemd-Timer) abfragen – ohne Rootrechte.
fn query_timer(flag: &AtomicU8) {
    let state = match proc::output(
        proc::SYSTEMCTL,
        &["is-enabled", TIMER],
        Duration::from_secs(10),
        "systemctl",
    ) {
        Ok(o) => match String::from_utf8_lossy(&o.stdout).trim() {
            "enabled" => TIMER_ON,
            "disabled" => TIMER_OFF,
            _ => TIMER_MISSING,
        },
        Err(_) => TIMER_MISSING,
    };
    flag.store(state, Ordering::Relaxed);
}

/// Automatische Updates ein- oder ausschalten: `pkexec systemctl enable|disable --now` (feste Argumente).
fn switch_timer(s: &State, ctx: &egui::Context, on: bool) {
    let verb = if on { "enable" } else { "disable" };
    let r = proc::output(
        proc::PKEXEC,
        &[proc::SYSTEMCTL, verb, "--now", TIMER],
        Duration::from_secs(10 * 60),
        "pkexec systemctl",
    );
    let flag = lock(s).timer.clone();
    let mut g = lock(s);
    match r {
        Ok(o) if o.status.success() => g.log(if on {
            "Automatische Updates sind eingeschaltet."
        } else {
            "Automatische Updates sind ausgeschaltet."
        }),
        Ok(o) if proc::root_cancelled(&o.status) => g.log("Abgebrochen – nichts geändert."),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            g.log(format!("Automatische Updates ließen sich nicht ändern: {err}"));
        }
        Err(e) => g.log(format!("Automatische Updates ließen sich nicht ändern: {e:#}")),
    }
    drop(g);
    query_timer(&flag);
    ctx.request_repaint();
}

/// Gemeinsame Einstellungen des Agenten-Updates neu einlesen.
fn read_agent_settings(g: &mut Shared) {
    g.agent_auto = !Config::read(std::path::Path::new(SYSTEM_CONFIG))
        .unwrap_or_default()
        .disable_agent_auto_update;
    g.kanal = selfupdate::channel();
}

/// Einstellung für alle über den Root-Teil ändern (polkit fragt nach dem Passwort).
fn root_setting(s: &State, ctx: &egui::Context, args: &[&str], done: &str) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let r = proc::run_as_root_captured(&args);
    let mut g = lock(s);
    match r {
        Ok(o) if o.status.success() => g.log(done),
        Ok(o) if proc::root_cancelled(&o.status) => g.log("Abgebrochen – nichts geändert."),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            g.log(format!("Die Einstellung ließ sich nicht ändern: {err}"));
        }
        Err(e) => g.log(format!("Die Einstellung ließ sich nicht ändern: {e:#}")),
    }
    read_agent_settings(&mut g);
    drop(g);
    ctx.request_repaint();
}

// ---------------------------------------------------------------------------
// Fenster
// ---------------------------------------------------------------------------

use crate::kern::ansicht::Page;

struct App {
    system: super::system::System,
    verlauf: crate::kern::verlauf::Verlauf,
    s: State,
    /// Eigene Einstellungen (nur einschränkend) und die des Systems (nur lesen).
    user_cfg: Config,
    system_cfg: Config,
    page: Page,
    plan_offen: bool,
    new_exclude: String,
    autostart: bool,
    /// Liegt diese Datei geschützt (installiert)? Sonst gibt es keine System-Updates.
    protected: bool,
}

#[derive(Default)]
struct Actions {
    ota: bool,
    search: bool,
    install: bool,
    agent_update: bool,
    exclude: Option<String>,
    include: Option<String>,
    save_cfg: bool,
    save_rules: bool,
    autostart: Option<bool>,
    timer: Option<bool>,
    /// Agent automatisch aktualisieren an/aus
    agent_auto: Option<bool>,
    /// Gewünschter Update-Kanal
    kanal: Option<crate::kern::kanal::Kanal>,
}

pub fn run() -> Result<()> {
    let Some(_instance) = proc::Lock::try_acquire(WINDOW_LOCK) else {
        if !signal_existing() {
            anyhow::bail!("Der Update-Agent ist schon geöffnet.");
        }
        return Ok(());
    };
    let icon = egui::IconData {
        rgba: crate::kern::icon::rgba(64, false),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id("update-agent")
            .with_icon(Arc::new(icon))
            .with_inner_size([940.0, 680.0])
            .with_min_inner_size([480.0, 360.0]),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
        .map_err(|e| anyhow::anyhow!("Fenster konnte nicht geöffnet werden: {e}"))?;
    if RESTART.load(Ordering::SeqCst) {
        drop(_instance);
        return Err(proc::restart_self(&["gui"]));
    }
    // Wie unter Windows: Schließen = weiter im Infobereich.
    if !proc::Lock::is_held("tray.lock") {
        let _ = proc::spawn_self(&["tray"]);
    }
    Ok(())
}

/// Die eingebaute Schrift hat nicht alle Zeichen (✓ ✗ → ⚠) – DejaVu Sans als Ersatz, falls vorhanden.
fn install_symbol_font(ctx: &egui::Context) {
    let Ok(bytes) = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf") else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("symbols".into(), Arc::new(egui::FontData::from_owned(bytes)));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            list.push("symbols".into());
        }
    }
    ctx.set_fonts(fonts);
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_symbol_font(&ctx);
        listen_for_show(ctx.clone());
        let app = Self {
            s: State::default(),
            user_cfg: Config::load_user().unwrap_or_default(),
            system_cfg: Config::read(std::path::Path::new(SYSTEM_CONFIG)).unwrap_or_default(),
            page: Page::Dashboard,
            plan_offen: false,
            system: Default::default(),
            verlauf: Default::default(),
            new_exclude: String::new(),
            autostart: autostart::is_enabled(),
            protected: proc::current_exe().is_ok_and(|e| proc::exe_is_protected(&e)),
        };
        if let Err(e) = Config::load_user() {
            lock(&app.s).log(format!("Eigene Einstellungen nicht lesbar: {e:#}"));
        }
        read_agent_settings(&mut lock(&app.s));
        let flag = lock(&app.s).timer.clone();
        thread::spawn(move || query_timer(&flag));
        start_job(&app.s, &ctx, "Suche nach Updates …", search_job);
        // Solange kein Tray läuft, übernimmt das offene Fenster den Minutentakt.
        let state = Arc::downgrade(&app.s);
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(60));
            let Some(s) = state.upgrade() else {
                break;
            };
            if !proc::Lock::is_held("tray.lock") && tray::suche_faellig(tray::letzte_suche()) {
                start_job(&s, &ctx, "Suche nach Updates …", search_job);
            }
        });
        app
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut acts = Actions::default();
        let s = self.s.clone();
        let mut g = lock(&s);
        let busy = g.busy.is_some();
        if !busy && ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            acts.search = true;
        }
        if !busy && g.restart {
            RESTART.store(true, Ordering::SeqCst);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        if !self.page.kompakt(ctx, g.pending(), g.kanal) {
            self.navigation(ctx, &g);
        }
        if self.page == Page::Schedule && !self.plan_offen {
            let flag = g.timer.clone();
            let ctx = ctx.clone();
            thread::spawn(move || {
                query_timer(&flag);
                ctx.request_repaint();
            });
        }
        self.plan_offen = self.page == Page::Schedule;
        if self.page == Page::Updates && ctx.screen_rect().height() >= 560.0 {
            egui::TopBottomPanel::bottom("log")
                .resizable(true)
                .max_height(ctx.screen_rect().height() * 0.32)
                .default_height(110.0)
                .show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Verlauf").strong());
                        if ui.small_button("Alles anzeigen").clicked() {
                            self.page = Page::History;
                        }
                    });
                    log_view(ui, &g.log);
                });
        }
        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Updates => self.page_updates(ui, &mut g, busy, &mut acts),
            Page::History => {
                page_title(ui, "Verlauf");
                self.verlauf.anzeigen(ui, &log_path().unwrap_or_default(), &g.log);
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Anzeige der Sitzung leeren").clicked() {
                        g.log.clear();
                    }
                    if let Some(path) = log_path() {
                        if ui.small_button("Logdatei öffnen").clicked() {
                            proc::open(&path.to_string_lossy());
                        }
                    }
                });
            }
            Page::Dashboard => {
                egui::ScrollArea::vertical().id_salt(self.page).show(ui, |ui| {
                    let u = crate::kern::ansicht::Uebersicht {
                        kanal: g.kanal,
                        zuletzt: g.last_search.as_deref(),
                        aufgabe: g.busy.as_deref(),
                        offen: g.pending(),
                        unvollstaendig: !g.errors.is_empty() || g.agent_fehler,
                        regeln: &self.user_cfg.suche,
                    };
                    acts.search |= u.dashboard(
                        ui,
                        &mut self.page,
                        request_from(&g.rows).len(),
                        g.reboot,
                        g.agent_update.as_deref(),
                    );
                });
            }
            Page::System => {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.system.anzeigen(ui));
            }
            Page::Agent => {
                egui::ScrollArea::vertical().id_salt(self.page).show(ui, |ui| {
                    ui.heading(format!("Update-Agent {} · {}", crate::VERSION, g.kanal.anzeige()));
                    acts.ota = ui.add_enabled(!busy, egui::Button::new("Nur Agent prüfen")).clicked();
                    if let Some(v) = g.agent_update.clone() {
                        self.agent_banner(ui, &v, busy, &mut acts);
                    }
                    if g.agent_fehler {
                        ui.label("Prüfung fehlgeschlagen. Details im Verlauf.");
                    }
                    if let Some(msg) = &g.agent_status {
                        ui.label(msg);
                    }
                    if let Some(text) = &g.busy {
                        ui.label(text);
                    }
                    acts.kanal = g.kanal.auswahl(ui, !busy && self.protected);
                    ui.separator();
                    crate::kern::ansicht::versionen(ui);
                });
            }
            Page::Queue => {
                egui::ScrollArea::vertical().id_salt(self.page).show(ui, |ui| {
                    ui.heading("Warteschlange");
                    if let Some(msg) = &g.busy {
                        ui.label(msg);
                    }
                    if ui.button("Auswahl bearbeiten und installieren").clicked() {
                        self.page = Page::Updates;
                    }
                    for r in &g.rows {
                        if r.selected || r.state != RowState::Idle {
                            let status = match r.state {
                                RowState::Idle => "Ausgewählt",
                                RowState::Running => "Läuft",
                                RowState::Ok => "Fertig",
                                RowState::Failed => "Fehler",
                            };
                            ui.label(format!("{status} · {} → {}", r.pkg.name, r.pkg.to));
                        }
                    }
                });
            }

            Page::General => {
                crate::kern::ansicht::design(ui);
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.page_general(ui, &g, busy, &mut acts));
            }
            Page::Schedule => {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.page_schedule(ui, &g, busy, &mut acts));
            }
            Page::Exclusions => self.page_exclusions(ui, &mut acts),
            Page::About => {
                egui::ScrollArea::vertical().id_salt(self.page).show(ui, page_about);
            }
        });
        drop(g);
        self.run_actions(ctx, acts);
    }
}

impl App {
    fn navigation(&mut self, ctx: &egui::Context, g: &Shared) {
        let pending = g.pending();
        let excluded = self.user_cfg.exclude.len();
        egui::SidePanel::left("nav")
            .resizable(false)
            .exact_width(200.0)
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.heading(TITLE);
                ui.add_space(10.0);
                egui::CollapsingHeader::new(RichText::new("Übersicht").strong())
                    .id_salt("nav_overview")
                    .default_open(true)
                    .show(ui, |ui| {
                        let updates = if g.busy.is_some() {
                            "Updates  ⟳".to_string()
                        } else if pending > 0 {
                            format!("Updates ({pending})")
                        } else {
                            "Updates".to_string()
                        };
                        self.nav_item(ui, Page::Dashboard, "Dashboard");
                        self.nav_item(ui, Page::Updates, &updates);
                        self.nav_item(ui, Page::Queue, "Warteschlange");

                        self.nav_item(ui, Page::System, "System");
                        self.nav_item(ui, Page::Agent, "Update-Agent");
                        self.nav_item(ui, Page::History, "Verlauf");
                    });
                egui::CollapsingHeader::new(RichText::new("Einstellungen").strong())
                    .id_salt("nav_settings")
                    .default_open(true)
                    .show(ui, |ui| {
                        self.nav_item(ui, Page::General, "Allgemein");
                        self.nav_item(ui, Page::Schedule, "Automatisch installieren");
                        self.nav_item(ui, Page::Exclusions, &format!("Ausschlüsse ({excluded})"));
                        self.nav_item(ui, Page::About, "Info");
                    });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(8.0);
                    if g.reboot {
                        ui.label(RichText::new("⚠ Neustart nötig").color(ORANGE));
                    }
                });
            });
    }

    fn nav_item(&mut self, ui: &mut egui::Ui, page: Page, label: &str) {
        let selected = self.page == page;
        let text = if selected {
            RichText::new(label).strong()
        } else {
            RichText::new(label)
        };
        let clicked = ui
            .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                ui.add(egui::Button::selectable(selected, text))
            })
            .inner
            .clicked();
        if clicked {
            self.page = page;
            ui.ctx().request_repaint();
        }
    }

    fn page_updates(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        let pending = g.pending();
        let selected = request_from(&g.rows).len();
        let needs_password = g
            .rows
            .iter()
            .any(|r| r.selected && r.state != RowState::Ok && r.source.needs_root());

        crate::kern::ansicht::Uebersicht {
            kanal: g.kanal,
            offen: pending,
            zuletzt: g.last_search.as_deref(),
            aufgabe: g.busy.as_deref(),
            unvollstaendig: !g.errors.is_empty() || g.agent_fehler,
            regeln: &self.user_cfg.suche,
        }
        .anzeigen(ui, |ui| {
            spinner(ui, 16.0);
        });
        if let Some(v) = g.agent_update.clone() {
            self.agent_banner(ui, &v, busy, acts);
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = if selected > 0 {
                format!("{} installieren", count(selected, "Update"))
            } else {
                "Installieren".to_string()
            };
            let enabled = !busy && selected > 0 && (self.protected || !needs_password);
            let button = if enabled {
                egui::Button::new(RichText::new(label).strong().color(Color32::WHITE)).fill(BLUE)
            } else {
                egui::Button::new(RichText::new(label).strong())
            };
            let why = if selected == 0 {
                "Nichts ausgewählt"
            } else if busy {
                "Bitte warten, bis die aktuelle Aufgabe fertig ist"
            } else {
                "System-Updates gehen nur mit dem installierten Update-Agent"
            };
            let r = ui
                .add_enabled(enabled, button.min_size(egui::vec2(170.0, 26.0)))
                .on_disabled_hover_text(why);
            let r = if needs_password {
                r.on_hover_text("Für System-Updates fragt Ubuntu einmal nach deinem Passwort.")
            } else {
                r
            };
            acts.install = r.clicked();
            acts.search |= ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Nach Updates suchen").min_size(egui::vec2(0.0, 26.0)),
                )
                .on_hover_text("Taste F5")
                .clicked();
        });

        if g.reboot {
            banner(ui, "Ein Neustart ist nötig, um Updates abzuschließen.");
        }
        if !self.protected {
            banner(
                ui,
                "Diese Kopie ist nicht installiert. System-Updates gehen nur mit dem installierten \
                 Update-Agent (Paket update-agent).",
            );
        }
        for e in &g.errors {
            banner(ui, &format!("Suche nicht vollständig – {e}"));
        }

        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for source in Source::ALL {
                let n = g.rows.iter().filter(|r| r.source == source).count();
                if n == 0 {
                    continue;
                }
                let header = format!("{} – {}", source.title(), count(n, "Update"));
                egui::CollapsingHeader::new(RichText::new(header).strong())
                    .id_salt(source.title())
                    .default_open(n <= 40)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (text, value) in [("Alle auswählen", true), ("Keine", false)] {
                                if ui.add_enabled(!busy, egui::Button::new(text).small()).clicked() {
                                    for r in g.rows.iter_mut().filter(|r| r.source == source) {
                                        r.selected = value;
                                    }
                                }
                            }
                        });
                        for r in g.rows.iter_mut().filter(|r| r.source == source) {
                            draw_row(ui, r, busy, acts);
                        }
                    });
            }
        });
    }

    fn page_general(&mut self, ui: &mut egui::Ui, g: &Shared, busy: bool, acts: &mut Actions) {
        page_title(ui, "Allgemein");
        section(ui, "Start", |ui| {
            let mut on = self.autostart;
            if ui
                .checkbox(&mut on, "Beim Anmelden im Infobereich starten")
                .on_hover_text("Startet die Hintergrundsuche nach deinen Regeln.")
                .changed()
            {
                acts.autostart = Some(on);
            }
            hint(
                ui,
                "Schließt du das Fenster, läuft der Update-Agent im Infobereich weiter.",
            );
        });
        section(ui, "Suchregeln im Infobereich", |ui| {
            acts.save_rules = self.user_cfg.suche.bearbeiten(ui);
        });
        section(ui, "Quellen", |ui| {
            for (label, user, system) in [
                (
                    "Snap-Apps einbeziehen",
                    &mut self.user_cfg.disable_snap,
                    self.system_cfg.disable_snap,
                ),
                (
                    "Flatpak-Apps einbeziehen",
                    &mut self.user_cfg.disable_flatpak,
                    self.system_cfg.disable_flatpak,
                ),
            ] {
                let mut on = !*user && !system;
                let r = ui.add_enabled(!system, egui::Checkbox::new(&mut on, label));
                if system {
                    r.on_disabled_hover_text("Vom Administrator abgeschaltet");
                } else if r.changed() {
                    *user = !on;
                    acts.save_cfg = true;
                }
            }
            hint(ui, "System-Updates (apt) sind immer dabei.");
        });
        // Wie unter Windows. Gilt für alle Benutzer, darum fragt Ubuntu nach dem Passwort.
        section(ui, "Update-Agent selbst", |ui| {
            let ok = !busy && self.protected;
            let mut on = g.agent_auto;
            let r = ui
                .add_enabled(
                    ok,
                    egui::Checkbox::new(&mut on, "Update-Agent automatisch aktualisieren"),
                )
                .on_hover_text("Danach wirst du nach deinem Passwort gefragt.")
                .on_disabled_hover_text("Geht nur, wenn der Update-Agent als Paket installiert ist.");
            if r.changed() {
                acts.agent_auto = Some(on);
            }
            hint(
                ui,
                "Neue Versionen werden bei den automatischen Updates installiert, ohne Rückfrage. \
                 Es wird nur installiert, was nachweislich vom Hersteller stammt (signiert).",
            );
            acts.kanal = g.kanal.auswahl(ui, ok);
        });
    }

    fn page_schedule(&mut self, ui: &mut egui::Ui, g: &Shared, busy: bool, acts: &mut Actions) {
        page_title(ui, "Automatisch installieren");
        ui.label(
            "Installiert jeden Sonntag gegen 3 Uhr alle Updates – auch wenn niemand angemeldet ist. \
             War der Rechner aus, passiert es beim nächsten Start.",
        );
        ui.add_space(8.0);
        match g.timer.load(Ordering::Relaxed) {
            TIMER_UNKNOWN => {
                ui.horizontal(|ui| {
                    spinner(ui, 14.0);
                    ui.label("Wird abgefragt …");
                });
            }
            TIMER_MISSING => {
                ui.label(RichText::new("Nicht verfügbar – dazu muss der Update-Agent installiert sein.").weak());
            }
            state => {
                let on = state == TIMER_ON;
                ui.horizontal(|ui| {
                    if on {
                        ui.label(RichText::new("● Eingeschaltet").color(GREEN).strong());
                    } else {
                        ui.label(RichText::new("Ausgeschaltet").weak());
                    }
                    let text = if on { "Ausschalten" } else { "Einschalten" };
                    if ui
                        .add_enabled(!busy, egui::Button::new(text))
                        .on_hover_text("Ubuntu fragt dafür nach deinem Passwort.")
                        .clicked()
                    {
                        acts.timer = Some(!on);
                    }
                });
            }
        }
        ui.add_space(8.0);
        hint(
            ui,
            &format!(
                "Für die automatischen Updates gelten nur Ausschlüsse, die ein Administrator in {SYSTEM_CONFIG} \
                 einträgt – nicht die aus diesem Fenster."
            ),
        );
    }

    fn page_exclusions(&mut self, ui: &mut egui::Ui, acts: &mut Actions) {
        page_title(ui, "Ausschlüsse");
        ui.label("Diese Pakete werden nie aktualisiert (gilt für dieses Fenster und den Infobereich).");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.new_exclude).hint_text("Paketname, z. B. firefox"));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Hinzufügen").clicked() || enter) && !self.new_exclude.trim().is_empty() {
                acts.exclude = Some(self.new_exclude.trim().to_string());
                self.new_exclude.clear();
            }
        });
        ui.add_space(6.0);
        for id in self.user_cfg.exclude.clone() {
            ui.horizontal(|ui| {
                ui.label(&id);
                if ui.small_button("Entfernen").clicked() {
                    acts.include = Some(id.clone());
                }
            });
        }
        for id in &self.system_cfg.exclude {
            ui.label(RichText::new(format!("{id}  (vom Administrator)")).weak());
        }
        if self.user_cfg.exclude.is_empty() && self.system_cfg.exclude.is_empty() {
            hint(
                ui,
                "Noch keine. Tipp: Rechtsklick auf ein Update → „Nie aktualisieren“.",
            );
        }
    }

    fn run_actions(&mut self, ctx: &egui::Context, acts: Actions) {
        if acts.ota {
            start_job(&self.s, ctx, "Agent wird geprüft …", agent_pruefen);
        }
        if acts.search {
            start_job(&self.s, ctx, "Suche nach Updates …", search_job);
        }
        if acts.install {
            start_job(&self.s, ctx, "Installiere Updates …", install_job);
        }
        if acts.agent_update {
            start_job(&self.s, ctx, "Update-Agent wird aktualisiert …", agent_update_job);
        }
        if let Some(id) = acts.exclude {
            if !self.user_cfg.is_excluded(&id) {
                self.user_cfg.exclude.push(id.clone());
            }
            lock(&self.s).rows.retain(|r| !r.pkg.id.eq_ignore_ascii_case(&id));
            self.save_cfg();
        }
        if let Some(id) = acts.include {
            self.user_cfg.exclude.retain(|e| e != &id);
            self.save_cfg();
            lock(&self.s).log(format!("{id} wird wieder aktualisiert (ab der nächsten Suche)."));
        }
        if acts.save_rules {
            self.save_cfg();
        }
        if acts.save_cfg {
            self.save_cfg();
            start_job(&self.s, ctx, "Suche nach Updates …", search_job);
        }
        if let Some(on) = acts.autostart {
            match autostart::set(on) {
                Ok(()) => self.autostart = on,
                Err(e) => lock(&self.s).log(format!("Autostart ließ sich nicht ändern: {e:#}")),
            }
        }
        if let Some(on) = acts.timer {
            let job: fn(&State, &egui::Context) = if on {
                |s, c| switch_timer(s, c, true)
            } else {
                |s, c| switch_timer(s, c, false)
            };
            start_job(&self.s, ctx, "Bitte das Passwort eingeben …", job);
        }
        self.run_agent_settings(ctx, acts.agent_auto, acts.kanal);
    }

    /// Hinweis auf eine neue Version des Agenten, mit Knopf zum Aktualisieren.
    fn agent_banner(&self, ui: &mut egui::Ui, version: &str, busy: bool, acts: &mut Actions) {
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(BLUE.gamma_multiply(0.12))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Neue Version {version} des Update-Agents ist da."));
                    let ok = !busy && self.protected;
                    let b = ui.add_enabled(ok, egui::Button::new("Jetzt aktualisieren"));
                    if b.clicked() {
                        acts.agent_update = true;
                    }
                    if self.protected {
                        b.on_hover_text("Danach wirst du nach deinem Passwort gefragt.");
                    } else {
                        b.on_disabled_hover_text("Geht nur, wenn der Update-Agent als Paket installiert ist.");
                    }
                });
            });
    }

    fn run_agent_settings(
        &mut self,
        ctx: &egui::Context,
        agent_auto: Option<bool>,
        kanal: Option<crate::kern::kanal::Kanal>,
    ) {
        if let Some(on) = agent_auto {
            let job: fn(&State, &egui::Context) = if on {
                |s, c| {
                    root_setting(
                        s,
                        c,
                        &["agent-auto-update", "on"],
                        "Der Update-Agent aktualisiert sich jetzt automatisch.",
                    )
                }
            } else {
                |s, c| {
                    root_setting(
                        s,
                        c,
                        &["agent-auto-update", "off"],
                        "Der Update-Agent aktualisiert sich nicht mehr automatisch.",
                    )
                }
            };
            start_job(&self.s, ctx, "Bitte das Passwort eingeben …", job);
        }
        if let Some(neu) = kanal {
            start_job(&self.s, ctx, "Bitte das Passwort eingeben …", move |s, c| {
                let vorher = lock(s).kanal;
                root_setting(
                    s,
                    c,
                    &["channel", neu.name()],
                    &format!("Update-Kanal geändert auf {}", neu.anzeige()),
                );
                if lock(s).kanal != vorher {
                    lock(s).agent_update = None;
                    agent_pruefen(s, c);
                }
            });
        }
    }

    fn save_cfg(&mut self) {
        if let Err(e) = self.user_cfg.save_user() {
            lock(&self.s).log(format!("Einstellungen nicht gespeichert: {e:#}"));
        }
    }
}

fn draw_row(ui: &mut egui::Ui, r: &mut Row, busy: bool, acts: &mut Actions) {
    ui.horizontal(|ui| {
        let editable = !busy && r.state != RowState::Ok;
        ui.add_enabled(editable, egui::Checkbox::without_text(&mut r.selected));
        let name = ui.label(RichText::new(&r.pkg.name).strong());
        if r.pkg.name != r.pkg.id {
            ui.label(RichText::new(&r.pkg.id).weak().small());
        }
        let from = if r.pkg.from.is_empty() { "?" } else { &r.pkg.from };
        ui.label(RichText::new(format!("{from} → {}", r.pkg.to)).weak());
        match r.state {
            RowState::Running => {
                spinner(ui, 14.0);
            }
            RowState::Ok => {
                ui.label(RichText::new("✓").color(GREEN).strong());
            }
            RowState::Failed => {
                let why = r.error.clone().unwrap_or_default();
                ui.label(RichText::new("✗ nicht geklappt").color(ui.visuals().error_fg_color))
                    .on_hover_text(why);
            }
            RowState::Idle => {}
        }
        name.context_menu(|ui| {
            if ui.button("Nie aktualisieren").clicked() {
                acts.exclude = Some(r.pkg.id.clone());
                ui.close();
            }
        });
    });
}

fn page_about(ui: &mut egui::Ui) {
    page_title(ui, "Info");
    ui.label(format!("Update-Agent {}", crate::VERSION));
    ui.label("Updates für System (apt), Snap und Flatpak an einem Ort.");
    ui.add_space(8.0);
    if ui.button("Projektseite öffnen").clicked() {
        proc::open(PROJECT_URL);
    }
    if let Some(path) = log_path() {
        ui.add_space(8.0);
        hint(ui, &format!("Logdatei: {}", path.display()));
    }
}

// ---------------------------------------------------------------------------
// Bausteine
// ---------------------------------------------------------------------------

/// Lade-Symbol, das nur 4× pro Sekunde neu gezeichnet wird (egui-`Spinner` zeichnet ununterbrochen).
fn spinner(ui: &mut egui::Ui, size: f32) -> egui::Response {
    const FRAME: Duration = Duration::from_millis(250);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(FRAME);
        let step = (ui.input(|i| i.time) * 4.0).floor();
        let start = step * std::f64::consts::FRAC_PI_4;
        let radius = (size / 2.0) - 1.5;
        let points: Vec<egui::Pos2> = (0..=16)
            .map(|n| {
                let a = start + f64::from(n) / 16.0 * std::f64::consts::PI * 1.5;
                rect.center() + radius * egui::vec2(a.cos() as f32, a.sin() as f32)
            })
            .collect();
        let color = ui.visuals().strong_text_color();
        ui.painter()
            .add(egui::Shape::line(points, egui::Stroke::new(2.0_f32, color)));
    }
    response
}

fn banner(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(ui.visuals().warn_fg_color.gamma_multiply(0.12))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).color(ui.visuals().warn_fg_color));
            });
        });
}

fn log_view(ui: &mut egui::Ui, lines: &[String]) {
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for line in lines {
                let text = RichText::new(line).monospace().size(12.0);
                let text = if line.contains("Fehler") || line.contains("nicht geklappt") {
                    text.color(ui.visuals().error_fg_color)
                } else {
                    text
                };
                ui.label(text);
            }
        });
}

fn page_title(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.heading(title);
    ui.add_space(6.0);
}

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    ui.indent(title, add);
    ui.add_space(8.0);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).weak().small());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{Outcome, RootResult};

    fn pkg(id: &str) -> Pkg {
        Pkg {
            id: id.into(),
            name: id.into(),
            from: "1".into(),
            to: "2".into(),
        }
    }

    fn found() -> Found {
        Found {
            apt: vec![pkg("bash"), pkg("curl")],
            flatpak_user: vec![pkg("org.gimp.GIMP")],
            ..Default::default()
        }
    }

    #[test]
    fn search_keeps_deliberate_deselection() {
        let mut rows = rows_after_search(&found(), &[]);
        assert!(rows.iter().all(|r| r.selected));
        rows[1].selected = false; // curl abgehakt
        let again = rows_after_search(&found(), &rows);
        let curl = again.iter().find(|r| r.pkg.id == "curl").unwrap();
        assert!(!curl.selected);
        assert!(again.iter().find(|r| r.pkg.id == "bash").unwrap().selected);
    }

    #[test]
    fn request_splits_root_and_user_parts() {
        let mut rows = rows_after_search(&found(), &[]);
        rows[0].state = RowState::Ok; // bash schon erledigt
        let req = request_from(&rows);
        assert_eq!(req.root.apt, ["curl"]);
        assert_eq!(req.user_flatpak, ["org.gimp.GIMP"]);
        assert_eq!(req.len(), 2);
    }

    #[test]
    fn outcome_marks_rows() {
        let mut g = Shared {
            rows: rows_after_search(&found(), &[]),
            ..Default::default()
        };
        for r in &mut g.rows {
            r.state = RowState::Running;
        }
        let o = Outcome {
            result: RootResult {
                done: vec!["bash".into()],
                failed: vec![("curl".into(), "Netz weg".into())],
            },
            cancelled: false,
        };
        assert_eq!(apply_outcome(&mut g, Ok(o)), (1, 1));
        let state = |id: &str| g.rows.iter().find(|r| r.pkg.id == id).unwrap().state;
        assert_eq!(state("bash"), RowState::Ok);
        assert_eq!(state("curl"), RowState::Failed);
        // Nicht im Ergebnis (z. B. abgebrochen): wieder offen, kein Fehler.
        assert_eq!(state("org.gimp.GIMP"), RowState::Idle);
        assert_eq!(g.pending(), 2);
    }

    #[test]
    fn error_fails_all_running_rows() {
        let mut g = Shared {
            rows: rows_after_search(&found(), &[]),
            ..Default::default()
        };
        g.rows[0].state = RowState::Running;
        assert_eq!(apply_outcome(&mut g, Err("pkexec fehlt".into())), (0, 1));
        assert_eq!(g.rows[0].error.as_deref(), Some("pkexec fehlt"));
    }
}
