//! Kleine grafische Oberfläche (egui/eframe). Das Tray-Schnellmenü liegt in `tray.rs`.

use crate::win::agent::report;
use crate::win::daten::store::{self, Config};
use crate::win::engine::{self, Scope};
use crate::win::fenster::tray;
use crate::win::quellen::apps::{self, Installed, Upgrade};
use crate::win::quellen::winupdate::{self, WinChoice, WinUpdate};
use crate::win::system::autostart;
use crate::win::system::notify;
use crate::win::system::ps;
use crate::win::system::sys;
use eframe::egui::{self, Color32, RichText};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub(crate) const TITLE: &str = "Update-Agent";
const GREEN: Color32 = Color32::from_rgb(60, 160, 90);
const ORANGE: Color32 = Color32::from_rgb(230, 140, 20);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RowState {
    Idle,
    Running,
    Ok,
    Failed,
}

pub(crate) struct AppRow {
    pub up: Upgrade,
    pub selected: bool,
    pub excluded: bool,
    version_gesperrt: bool,
    pub state: RowState,
    /// Gewählte Zielversion; `None` = neueste (`up.available`).
    pub target: Option<String>,
    /// Verfügbare Versionen (erst nach "Andere Version wählen…" geladen).
    pub versions: Option<Vec<String>>,
    pub loading_versions: bool,
    /// Fehlermeldung der letzten Installation (als Tooltip).
    pub error: Option<String>,
    /// Wie oft das Update zuletzt hintereinander fehlgeschlagen ist (über Programmstarts hinweg).
    pub fail_count: u32,
    /// Der Nutzer hat das Häkchen selbst gesetzt oder entfernt – dann gilt seine Wahl, auch für
    /// „Alle Updates installieren“ im Tray (#11).
    pub user_choice: bool,
}

impl AppRow {
    pub fn target_version(&self) -> &str {
        self.target.as_deref().unwrap_or(&self.up.available)
    }

    /// Braucht diese Zeile eine UAC-Abfrage (Chocolatey ohne Adminrechte)?
    fn needs_elevation(&self, admin: bool) -> bool {
        !admin && self.up.source.needs_admin()
    }

    /// Steht diese Zeile noch zur Installation an?
    fn pending(&self) -> bool {
        !self.excluded && self.state != RowState::Ok
    }
}

/// Zustand, den UI-Thread, Tray und Hintergrund-Threads teilen.
#[derive(Default)]
pub(crate) struct Shared {
    bereich: Scope,
    paket: Option<(Upgrade, Vec<String>)>,
    inventar: Vec<String>,
    diagnose: String,
    pub busy: Option<String>,
    pub searched: bool,
    pub searching_apps: bool,
    pub searching_win: bool,
    /// Uhrzeit der letzten abgeschlossenen Suche.
    pub last_search: Option<String>,
    letzter_lauf: Option<std::time::SystemTime>,
    suchfehler: bool,
    /// Fortschritt der laufenden Installation (erledigt, gesamt).
    pub progress: Option<(usize, usize)>,
    pub apps: Vec<AppRow>,
    pub win: Vec<WinUpdate>,
    pub win_selected: bool,
    /// „Windows-Updates mitinstallieren“ wurde vom Nutzer selbst geändert.
    pub win_user_choice: bool,
    /// Angehakte optionale Windows-Updates (UpdateIDs). Nie vorausgewählt (#9).
    pub win_optional: Vec<String>,
    /// Erkannter Fehler für den Hinweis „Fehler melden“ (#14).
    pub problem: Option<String>,
    pub log: Vec<String>,
    pub reboot_pending: bool,
    /// Ein Installer hat in dieser Sitzung einen Neustart verlangt (steht nicht immer in der Registry).
    reboot_from_install: bool,
    pub choco: bool,
    pub office: bool,
    /// Fenster-Handle, um zu prüfen, ob das Fenster sichtbar ist (für Benachrichtigungen).
    pub hwnd: isize,
    /// Anzahl offener Updates bei der letzten Benachrichtigung (keine Wiederholungen).
    pub notified_total: usize,
    /// Installation fertig: installierte Version starten und diese Kopie beenden.
    pub relaunch_installed: bool,
    /// Beim Neustart nach einer Erstinstallation den Hinweis „läuft im Infobereich“ zeigen.
    pub relaunch_welcome: bool,
    /// Deinstallation fertig: Programm beenden.
    pub exit_requested: bool,
    /// Neuere Agent-Version (Selbst-Update), falls gefunden.
    pub agent_update: Option<crate::win::agent::selfupdate::Release>,
    /// Warum nicht nach Agent-Updates gesucht werden kann (nicht eingerichtet / Prüfung fehlgeschlagen).
    pub agent_update_note: Option<String>,
    /// Installiert der geplante Task neue Agent-Versionen selbst (Task da, Automatik an)?
    pub agent_auto: bool,
    /// Nach einer Suche: Tray prüft, ob inzwischen eine neuere Version installiert wurde.
    pub restart_check: bool,
    /// Version, für die schon eine Benachrichtigung kam (nur einmal pro Version).
    notified_agent_version: Option<String>,
    /// Nach einem Selbst-Update: vorherige Version – für den Hinweisbalken, bis er geschlossen wird.
    pub updated_from: Option<String>,
    /// "Was ist neu" in der laufenden Version (Release-Notizen).
    pub release_notes: Option<String>,
    /// Läuft gerade eine Agent-Update-Prüfung (eigener Thread, blockiert keine Installation)?
    agent_checking: bool,
    agent_geprueft: bool,
    /// Tatsächlich eingestellter Systemkanal.
    pub kanal: crate::kern::kanal::Kanal,
}

impl Shared {
    /// Fehler merken: Hinweis „Fehler melden“ im Fenster, auch nach einem Neustart.
    pub fn note_problem(&mut self, what: impl Into<String>) {
        let what = what.into();
        #[cfg(not(test))]
        crate::win::agent::report::note_problem(&what);
        self.problem = Some(what);
    }

    /// Fehlgeschlagene Updates für den Fehlerbericht.
    pub fn failure_lines(&self) -> Vec<String> {
        self.apps
            .iter()
            .filter(|r| r.state == RowState::Failed || r.fail_count > 0)
            .map(|r| {
                let why = r.error.as_deref().unwrap_or("Fehler beim letzten Versuch");
                format!("{} ({}, {}): {why}", r.up.name, r.up.id, r.up.source.label())
            })
            .collect()
    }

    /// Zustand in Kurzform für das Diagnose-Fenster des Debug-Builds.
    pub fn debug_summary(&self) -> String {
        let apps: Vec<String> = self
            .apps
            .iter()
            .map(|r| {
                format!(
                    "  [{}] {} {} → {}{}{}",
                    if r.selected { "x" } else { " " },
                    r.up.id,
                    r.up.version,
                    r.target_version(),
                    if r.excluded { " (ausgeschlossen)" } else { "" },
                    if r.fail_count > 0 {
                        format!(" (Fehler: {})", r.fail_count)
                    } else {
                        String::new()
                    },
                )
            })
            .collect();
        format!(
            "busy: {:?}\nsearched: {}  apps: {}  win: {} (normale ausgewählt: {}, optionale: {:?})  reboot: {}\nletzte Suche: {:?}\n{}",
            self.busy,
            self.searched,
            self.apps.len(),
            self.win.len(),
            self.win_selected,
            self.win_optional,
            self.reboot_pending,
            self.last_search,
            apps.join("\n")
        )
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        crate::win::agent::debug::trace(|| format!("Verlauf: {msg}"));
        #[cfg(not(test))] // Tests schreiben nicht in die echte Logdatei.
        store::log(&msg);
        let ts = sys::local_now().hms();
        self.log.push(format!("{ts}  {msg}"));
        // Im Dauerbetrieb (Tray) nicht endlos wachsen; die Logdatei behält alles.
        if self.log.len() > 500 {
            self.log.drain(..100);
        }
    }

    /// Ein Installer meldet "Neustart nötig" – bleibt bis zum Programmende (also bis zum Neustart) bestehen.
    pub fn note_install_reboot(&mut self) {
        self.reboot_from_install = true;
        self.reboot_pending = true;
    }

    /// Neustart-Status aus der Registry übernehmen, ohne einen vom Installer verlangten zu verlieren.
    pub fn refresh_reboot(&mut self, registry_pending: bool) {
        self.reboot_pending = registry_pending || self.reboot_from_install;
    }

    /// Agent-Prüfung beginnen – `false`, wenn schon eine läuft.
    pub fn try_begin_agent_check(&mut self) -> bool {
        !std::mem::replace(&mut self.agent_checking, true)
    }

    pub fn end_agent_check(&mut self) {
        self.agent_checking = false;
    }

    /// Ergebnis der Agent-Update-Prüfung übernehmen. Gibt die Version zurück, wenn dafür
    /// eine Benachrichtigung fällig ist (einmal pro Version).
    pub fn apply_agent_check(&mut self, check: crate::win::agent::selfupdate::Check) -> Option<String> {
        use crate::kern::ota::NOT_CONFIGURED;
        use crate::win::agent::selfupdate::Check;
        match check {
            Check::Available(r) => {
                self.agent_update_note = None;
                let version = r.version.clone();
                if self.agent_update.as_ref() != Some(&r) {
                    self.log(format!("Neue Update-Agent-Version {version} verfügbar."));
                }
                self.agent_update = Some(r);
                if self.notified_agent_version.as_deref() == Some(version.as_str()) {
                    return None;
                }
                self.notified_agent_version = Some(version.clone());
                Some(version)
            }
            Check::UpToDate => {
                self.agent_update = None;
                self.agent_update_note = None;
                None
            }
            Check::NotConfigured => {
                self.agent_update = None;
                if self.agent_update_note.is_none() {
                    self.log(NOT_CONFIGURED);
                }
                self.agent_update_note = Some(NOT_CONFIGURED.to_string());
                None
            }
            Check::Failed(e) => {
                self.agent_update = None;
                let note = format!("Agent-Update konnte nicht geprüft werden: {e}");
                if self.agent_update_note.as_deref() != Some(note.as_str()) {
                    self.log(note.clone());
                }
                self.agent_update_note = Some(note);
                None
            }
        }
    }

    /// Offene Updates: nicht ausgeschlossene Programme + Windows-Updates.
    /// Anstehende Updates – optionale Windows-Updates zählen nicht mit (sie sollen nicht drängen).
    pub fn pending_total(&self) -> usize {
        self.apps.iter().filter(|r| r.pending()).count() + self.win_regular_count()
    }

    /// Zahl der normalen (nicht optionalen) Windows-Updates.
    pub fn win_regular_count(&self) -> usize {
        self.win.iter().filter(|u| !u.optional).count()
    }

    /// Welche Windows-Updates die aktuelle Auswahl installieren würde.
    pub fn win_choice(&self) -> WinChoice {
        WinChoice {
            regular: self.win_selected && self.win_regular_count() > 0,
            optional_ids: self
                .win
                .iter()
                .filter(|u| u.optional && self.win_optional.contains(&u.id))
                .map(|u| u.id.clone())
                .collect(),
        }
    }
}

pub(crate) type State = Arc<Mutex<Shared>>;

fn lock(s: &State) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Was in einer Tabellenzeile angeklickt wurde (wird nach dem Zeichnen ausgeführt).
#[derive(Default)]
struct RowActions {
    load_versions: Option<Upgrade>,
    /// (Paket-ID, ausschließen?)
    toggle_exclude: Option<(String, bool)>,
}

mod pages;

use crate::kern::ansicht::Page;

pub struct App {
    verlauf: crate::kern::verlauf::Verlauf,
    purge: bool,
    plan: Option<std::sync::mpsc::Receiver<anyhow::Result<Option<crate::win::agent::schedule::Zeitplan>>>>,
    plan_text: String,
    plan_vorhanden: Option<bool>,
    plan_offen: bool,
    paket_id: String,
    choco_id: bool,
    ziel: String,
    filter: String,
    sperre: String,
    reboot_min: u32,
    reboot_danach: bool,
    rollback_bestaetigt: bool,

    s: State,
    cfg: Config,
    admin: bool,
    sched_time: String,
    /// `None` = täglich, sonst Wochentag für schtasks (MON, TUE, …).
    sched_day: Option<&'static str>,
    new_exclude: String,
    autostart: bool,
    hwnd: isize,
    tray_hint_shown: bool,
    tray_start: bool,
    page: Page,
    /// Offener Installations-Dialog
    install_form: Option<InstallForm>,
    /// Offene Rückfrage "Wirklich deinstallieren?"
    confirm_uninstall: bool,
    /// Offener Dialog „Fehler melden“ mit dem (änderbaren) Berichtstext.
    report_text: Option<String>,
    berichtsziel: Option<report::Ziel>,
    ziel_abfrage: Option<std::sync::mpsc::Receiver<anyhow::Result<report::Ziel>>>,
    versand: Option<std::sync::mpsc::Receiver<anyhow::Result<()>>>,
    versand_fehler: Option<String>,
    /// Anonyme Kennung für Fehlerberichte.
    report_id: String,
    /// Installierte Version (beim Start ermittelt), `None` = nicht installiert.
    installed: Option<String>,
    /// Läuft gerade die installierte EXE?
    running_installed: bool,
}

/// Eingaben im Dialog "Auf diesem PC installieren".
struct InstallForm {
    autostart: bool,
    start_menu: bool,
    desktop: bool,
    schedule: bool,
    time: String,
    day: Option<&'static str>,
}

impl Default for InstallForm {
    fn default() -> Self {
        Self {
            autostart: true,
            start_menu: true,
            desktop: true,
            schedule: false,
            time: "03:00".into(),
            day: None,
        }
    }
}

/// Startet das Fenster. Mit `start_in_tray` bleibt es zunächst unsichtbar.
pub fn run(start_in_tray: bool, focus: bool) -> anyhow::Result<()> {
    // Eine heruntergeladene Kopie soll auch starten können, wenn die installierte Version
    // gerade im Tray läuft – sonst könnte man sie nicht über das Fenster aktualisieren.
    let foreign_copy = !sys::running_installed() && sys::installed_exe().exists();
    if !foreign_copy && win::existing_instance(focus) {
        return Ok(());
    }
    if sys::running_installed() {
        if let Err(e) = Config::vorbereiten() {
            store::log(&format!("Einstellungen konnten nicht vorbereitet werden: {e:#}"));
            crate::win::agent::report::note_problem(
                "Bitte config.json prüfen. Die gespeicherten Einstellungen konnten nicht geladen werden.",
            );
        }
    }
    win::detach_console();

    let icon = egui::IconData {
        rgba: crate::kern::icon::rgba(32, false),
        width: 32,
        height: 32,
    };
    let fenster = crate::win::daten::ablage::datei("app.ron");
    if !sys::safe_to_write(&fenster) {
        anyhow::bail!("Verknüpfung im Pfad der Fenstereinstellungen");
    }
    if let Some(dir) = fenster.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let options = eframe::NativeOptions {
        persistence_path: Some(fenster),
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(Arc::new(icon))
            .with_visible(!start_in_tray)
            .with_inner_size([940.0, 680.0])
            .with_min_inner_size([480.0, 360.0]),
        // Fenstergröße/-position und aufgeklappte Bereiche merken.
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, start_in_tray)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI-Fehler: {e}"))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start_in_tray: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_symbol_font(&ctx);
        let app = Self {
            s: State::default(),
            cfg: Config::load().unwrap_or_default(),
            admin: ps::is_admin(),
            sched_time: "03:00".into(),
            sched_day: None,

            new_exclude: String::new(),
            autostart: autostart::is_enabled(),
            hwnd: win::hwnd(cc).unwrap_or(0),
            tray_hint_shown: false,
            tray_start: start_in_tray,
            verlauf: Default::default(),
            purge: false,
            plan: None,
            plan_text: String::new(),
            plan_vorhanden: None,
            plan_offen: false,
            paket_id: String::new(),
            choco_id: false,
            ziel: String::new(),
            filter: String::new(),
            sperre: String::new(),
            reboot_min: 5,
            reboot_danach: false,
            rollback_bestaetigt: false,
            page: Page::Dashboard,
            install_form: None,
            confirm_uninstall: false,
            report_text: None,
            berichtsziel: report::ziel(),
            ziel_abfrage: None,
            versand: None,
            versand_fehler: None,
            report_id: crate::win::agent::report::anon_id(),
            installed: crate::win::agent::installer::installed_version(),
            running_installed: sys::running_installed(),
        };
        lock(&app.s).hwnd = app.hwnd;
        lock(&app.s).letzter_lauf = store::letzte_suche();
        lock(&app.s).problem = crate::win::agent::report::pending_problem();
        lock(&app.s).kanal = crate::win::agent::selfupdate::channel();

        // Ohne Fenster-Handle könnten wir das Fenster nicht zurückholen – dann kein Tray.
        if app.hwnd != 0 {
            let env = tray::Env {
                s: app.s.clone(),
                ctx: ctx.clone(),
                admin: app.admin,
                hwnd: app.hwnd,
            };
            if let Err(e) = tray::install(env) {
                lock(&app.s).log(format!("Symbol im Infobereich nicht verfügbar: {e:#}"));
            }
        }

        // Erster Start nach einem Selbst-Update: deutlich melden, was passiert ist.
        if app.running_installed {
            if let Some(prev) = store::note_running_version(crate::win::agent::installer::VERSION) {
                let now = crate::win::agent::installer::VERSION;
                {
                    let mut g = lock(&app.s);
                    g.log(format!("Update-Agent wurde von {prev} auf {now} aktualisiert."));
                    g.updated_from = Some(prev.clone());
                }
                // Benachrichtigung und Release-Notizen im Hintergrund – beides startet externe Programme
                // und darf den Start des Fensters und des Tray-Symbols nicht aufhalten.
                let show_toast = !win::is_visible(app.hwnd);
                let (s, ctx2) = (app.s.clone(), ctx.clone());
                thread::spawn(move || {
                    if show_toast {
                        notify::toast("Update-Agent aktualisiert", &format!("Version {prev} → {now}"));
                    }
                    let notes = crate::win::agent::selfupdate::release_notes(now);
                    lock(&s).release_notes = notes;
                    ctx2.request_repaint();
                });
            }
        }

        if !start_in_tray || suche_faellig(&app.s) {
            start_job(&app.s, &ctx, app.admin, search);
        }

        // Regelmäßige Suche im Hintergrund: jede Minute nach der Uhr prüfen (ein langer Schlaf würde sich
        // im Standby verschieben), im Akkubetrieb aussetzen und danach nachholen.
        let (s, ctx2, admin) = (app.s.clone(), ctx.clone(), app.admin);
        thread::Builder::new()
            .name("hintergrundsuche".into())
            .spawn(move || loop {
                thread::sleep(Duration::from_secs(60));
                if suche_faellig(&s) {
                    start_job(&s, &ctx2, admin, search);
                }
            })
            .ok();

        app
    }
}

/// Die eingebaute egui-Schrift hat keine Pfeile (↑ ↓) – Segoe UI Symbol aus Windows
/// als Ersatzschrift anhängen. Fehlt sie, bleibt alles wie es ist.
fn install_symbol_font(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let Ok(bytes) = std::fs::read(format!(r"{windir}\Fonts\seguisym.ttf")) else {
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

/// Startet eine Aufgabe in einem Hintergrund-Thread – aber nur, wenn gerade keine läuft.
/// Prüfen und Belegen passieren unter derselben Sperre, damit nie zwei Aufgaben
/// gleichzeitig die Liste verändern. Gibt `false` zurück, wenn schon etwas läuft.
pub(crate) fn start_job<F>(s: &State, ctx: &egui::Context, admin: bool, job: F) -> bool
where
    F: FnOnce(&State, &egui::Context, bool) + Send + 'static,
{
    {
        let mut g = lock(s);
        if g.busy.is_some() {
            return false;
        }
        g.busy = Some("Starte …".into());
    }
    let (s, ctx) = (s.clone(), ctx.clone());
    let name = std::any::type_name::<F>();
    thread::spawn(move || {
        let started = std::time::Instant::now();
        crate::win::agent::debug::trace(|| format!("Job Start: {name}"));
        // Stürzt eine Aufgabe ab, bleibt die Oberfläche bedienbar ("beschäftigt" wird zurückgesetzt).
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&s, &ctx, admin)));
        let mut g = lock(&s);
        if result.is_err() {
            g.log("Unerwarteter Fehler – bitte erneut versuchen. Details stehen in der Logdatei.");
        }
        crate::win::agent::debug::trace(|| {
            format!(
                "Job Ende nach {} ms (Absturz: {}): {name}",
                started.elapsed().as_millis(),
                result.is_err()
            )
        });
        g.busy = None;
        g.progress = None;
        g.searching_apps = false;
        g.searching_win = false;
        drop(g);
        ctx.request_repaint();
    });
    true
}

fn set_busy(s: &State, ctx: &egui::Context, msg: &str) {
    crate::win::agent::debug::trace(|| format!("Status: {msg}"));
    lock(s).busy = Some(msg.to_string());
    ctx.request_repaint();
}

/// Soll sich die Oberfläche neu starten? Nur wenn nichts läuft und inzwischen eine neuere
/// Version installiert ist (z. B. vom geplanten Task).
pub fn should_restart(installed: Option<&str>, own: &str, busy: bool) -> bool {
    !busy && installed.is_some_and(|v| crate::win::agent::selfupdate::is_newer(v, own))
}

pub(crate) fn search(s: &State, ctx: &egui::Context, _admin: bool) {
    suche(s, ctx, Scope::default());
}
fn suche(s: &State, ctx: &egui::Context, scope: Scope) {
    {
        let mut g = lock(s);
        g.bereich = scope;
        g.searching_apps = scope.apps();
        g.searching_win = scope.windows();
    }
    if scope.apps() {
        set_busy(s, ctx, "Suche Programm-Updates …");
    }
    // Ist die Konfiguration beschädigt, kennen wir die Ausschlüsse nicht –
    // dann nichts vorauswählen, damit nichts Ausgeschlossenes installiert wird.
    let (cfg, cfg_ok) = match Config::load() {
        Ok(c) => (c, true),
        Err(e) => {
            lock(s).log(format!("Einstellungsdatei beschädigt – nichts vorausgewählt: {e:#}"));
            (Config::default(), false)
        }
    };
    let found = scope.programme(&cfg);
    let fails = store::failure_counts();
    {
        let mut g = lock(s);
        for e in &found.errors {
            g.log(format!("Fehler: {e}"));
        }
        if let Some(e) = found.errors.first() {
            g.note_problem(format!("Fehler bei der Suche: {e}"));
        }
        g.choco = found.choco_available;
        g.office = found.office_available;
        let old = std::mem::take(&mut g.apps);
        g.apps = found
            .upgrades
            .into_iter()
            .map(|up| {
                let excluded = engine::gesperrt(&cfg, &up);
                let fail_count = fails.get(&up.id).copied().unwrap_or(0);
                let mut row = AppRow {
                    // Wiederholt fehlschlagende Updates nicht automatisch erneut vorauswählen.
                    selected: cfg_ok && !excluded && fail_count < FAIL_HINT_AFTER,
                    excluded,
                    version_gesperrt: cfg.automation.blockiert(&up.id, &up.available),
                    up,
                    state: RowState::Idle,
                    target: None,
                    versions: None,
                    loading_versions: false,
                    error: None,
                    fail_count,
                    user_choice: false,
                };
                // Auswahl und gewählte Version behalten, solange sich am Paket nichts geändert hat.
                if let Some(prev) = old.iter().find(|p| {
                    p.up.id == row.up.id
                        && p.up.version == row.up.version
                        && p.up.available == row.up.available
                        && p.state != RowState::Ok
                }) {
                    row.selected = cfg_ok && prev.selected && !excluded;
                    row.user_choice = prev.user_choice;
                    row.target = prev.target.clone();
                    row.versions = prev.versions.clone();
                }
                row
            })
            .collect();
        g.searching_apps = false;
        let n = g.apps.len();
        if scope.apps() {
            g.log(format!("{} gefunden", crate::kern::text::count(n, "Programm-Update")));
        }
    }
    ctx.request_repaint();

    if scope.windows() {
        set_busy(s, ctx, "Suche Windows-Updates …");
    }
    let result = scope.system();
    let reboot = ps::reboot_pending();
    let mut g = lock(s);
    g.suchfehler = !cfg_ok || !found.errors.is_empty() || result.is_err();
    match result {
        Ok(ups) => {
            if scope.windows() {
                g.log(format!(
                    "{} gefunden",
                    crate::kern::text::count(ups.len(), "Windows-Update")
                ));
            }
            let regular = |l: &[WinUpdate]| -> Vec<WinUpdate> { l.iter().filter(|u| !u.optional).cloned().collect() };
            let (old_regular, new_regular) = (regular(&g.win), regular(&ups));
            let selected = win_selection_after_search(g.win_selected, &old_regular, &new_regular);
            g.win_optional
                .retain(|id| ups.iter().any(|u| u.optional && &u.id == id));
            if selected != g.win_selected || new_regular.is_empty() {
                // Neue Updates (oder keine mehr): die frühere Entscheidung des Nutzers gilt nicht mehr.
                g.win_user_choice = false;
            }
            g.win_selected = selected;
            g.win = ups;
        }
        Err(e) => {
            // Keine Liste von der vorigen Suche stehen lassen – sie würde sonst mitinstalliert.
            g.win.clear();
            g.win_optional.clear();
            g.log(format!("Fehler bei Windows Update: {e:#}"));
            g.note_problem(format!("Fehler bei der Suche nach Windows-Updates: {e:#}"));
        }
    }
    g.searching_win = false;
    g.refresh_reboot(reboot);
    g.searched = true;
    g.restart_check = true;
    g.last_search = Some(format!("{} · {}", sys::local_now().hm(), scope.titel()));
    if scope != Scope::default() {
        drop(g);
        return;
    }
    g.letzter_lauf = Some(std::time::SystemTime::now());

    // Benachrichtigen, wenn neue Updates da sind und das Fenster nicht offen ist.
    let total = g.pending_total();
    let notify_now = total > g.notified_total && !win::is_visible(g.hwnd);
    g.notified_total = total;
    drop(g);
    store::suche_merken();
    if notify_now {
        notify::toast(
            &format!("{} verfügbar", crate::kern::text::count(total, "Update")),
            "Rechtsklick auf das Update-Agent-Symbol zum Installieren.",
        );
    }

    agent_pruefen(s, ctx);
}

fn agent_pruefen(s: &State, ctx: &egui::Context) {
    // Neue Version des Agenten selbst? (nur für die installierte Version)
    // Eigener Thread: Hängt gh (bis zu 2 Minuten), bleibt das Installieren trotzdem möglich.
    if sys::running_installed() && lock(s).try_begin_agent_check() {
        let (s, ctx) = (s.clone(), ctx.clone());
        thread::spawn(move || {
            let kanal = crate::win::agent::selfupdate::channel();
            let check = crate::win::agent::selfupdate::check();
            let auto = matches!(check, crate::win::agent::selfupdate::Check::Available(_))
                && crate::win::agent::schedule::exists()
                && !Config::load().is_ok_and(|c| c.disable_agent_auto_update);
            let (due, visible) = {
                let mut g = lock(&s);
                g.end_agent_check();
                g.agent_geprueft = true;
                if kanal != crate::win::agent::selfupdate::channel() {
                    drop(g);
                    agent_pruefen(&s, &ctx);
                    return;
                }
                g.kanal = kanal;
                g.agent_auto = auto;
                (g.apply_agent_check(check), win::is_visible(g.hwnd))
            };
            ctx.request_repaint();
            if let (Some(v), false) = (due, visible) {
                let text = if auto {
                    format!("Version {v} wird bei den nächsten automatischen Updates installiert.")
                } else {
                    format!("Version {v} ist bereit – Rechtsklick auf das Symbol oder im Fenster installieren.")
                };
                notify::toast(&format!("Update-Agent {v} ist bereit"), &text);
            }
        });
    }
}

/// Lädt die neue Agent-Version, prüft sie und installiert sie (UAC); danach startet die neue Version.
pub(crate) fn update_agent(s: &State, ctx: &egui::Context, _admin: bool) {
    let Some(r) = lock(s).agent_update.clone() else {
        return;
    };
    // Die Neuinstallation beendet andere Agent-Prozesse – nie während einer laufenden Installation
    // (Fenster, Terminal, geplanter Task). Sperre bis nach der Installation halten.
    let Some(_work) = acquire_work_lock(s) else {
        ctx.request_repaint();
        return;
    };
    set_busy(s, ctx, &format!("Lade Update-Agent {} …", r.version));
    let result = crate::win::agent::selfupdate::download_mit_fortschritt(&r, |f| {
        let prozent = f.geladen.saturating_mul(100) / f.gesamt.max(1);
        set_busy(
            s,
            ctx,
            &format!(
                "Agent {} · {prozent} % · {} KiB/s · Versuch {}",
                r.version,
                f.bytes_pro_sekunde / 1024,
                f.versuch
            ),
        );
    })
    .and_then(|exe| {
        set_busy(s, ctx, &crate::kern::text::confirm_uac("neue Version wird installiert"));
        crate::win::agent::selfupdate::install(&exe)
    });
    let mut g = lock(s);
    let show = match result {
        Ok(()) => {
            g.log(format!(
                "Update-Agent {} installiert – starte neue Version …",
                r.version
            ));
            g.relaunch_installed = true;
            Some(g.hwnd)
        }
        Err(e) => {
            g.log(format!("Agent-Update fehlgeschlagen: {e:#}"));
            None
        }
    };
    // Erst den Zustand freigeben: ShowWindow schickt synchrone Nachrichten an den Haupt-Thread,
    // der seinerseits auf diesen Zustand wartet (Tray-Abgleich) – sonst Verklemmung.
    drop(g);
    if let Some(hwnd) = show {
        // Fenster zeigen: Der Neustart läuft im Zeichen-Durchlauf, der bei verstecktem Fenster ruht.
        win::show(hwnd);
    }
    ctx.request_repaint();
}

fn suche_faellig(s: &State) -> bool {
    let letzte = lock(s).letzter_lauf;
    Config::load().is_ok_and(|c| c.suche.faellig(letzte, sys::on_battery(), &sys::local_now().hm()))
}

/// Lade-Symbol, das nur 4× pro Sekunde neu gezeichnet wird. egui-`Spinner` fordert ununterbrochen
/// neue Bilder an – bei langen Suchen kostet das spürbar Akku (#10).
pub(crate) fn spinner(ui: &mut egui::Ui, size: f32) -> egui::Response {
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

/// Auswahl für „Alle Updates installieren“ aus dem Tray: Was der Nutzer selbst an- oder abgehakt hat,
/// bleibt so; sonst die Vorauswahl (anstehend und nicht wiederholt fehlgeschlagen).
pub(crate) fn tray_selection(selected: bool, pending: bool, user_choice: bool, fail_count: u32) -> bool {
    pending
        && if user_choice {
            selected
        } else {
            fail_count < FAIL_HINT_AFTER
        }
}

/// Auswahl vor „Alle Updates installieren“ aus dem Tray (Programme; Windows nur, wenn `with_windows`).
pub(crate) fn select_all(s: &State, with_windows: bool) {
    let mut g = lock(s);
    for r in g.apps.iter_mut() {
        r.selected = tray_selection(r.selected, r.pending(), r.user_choice, r.fail_count);
    }
    if with_windows && !g.win_user_choice {
        g.win_selected = !g.win.is_empty();
    }
}

/// Ab so vielen Fehlschlägen hintereinander wird empfohlen, das Programm auszuschließen.
const FAIL_HINT_AFTER: u32 = 2;

/// Zeile als "läuft" markieren und Fortschrittstext setzen.
fn begin_row(s: &State, ctx: &egui::Context, i: usize, up: &Upgrade) {
    let mut g = lock(s);
    if let Some(row) = g.apps.get_mut(i) {
        row.state = RowState::Running;
        row.error = None;
    }
    let step = match g.progress {
        Some((done, total)) => format!(" ({} von {total})", done + 1),
        None => String::new(),
    };
    g.busy = Some(format!("Aktualisiere {}{step} …", up.name));
    drop(g);
    ctx.request_repaint();
}

/// Ergebnis einer Zeile eintragen, protokollieren, Fehlschläge zählen.
/// Nach einem Downgrade wird das Programm ausgeschlossen, damit es nicht sofort wieder hochgezogen wird.
fn finish_row(g: &mut Shared, i: usize, up: &Upgrade, to: &str, result: Result<Installed, String>) {
    let ok = result.is_ok();
    let reboot = result == Ok(Installed::RebootRequired);
    let error = result.err();
    if reboot {
        g.note_install_reboot();
    }
    let arrow = apps::arrow(&up.version, to);
    let fails = store::record_result(&up.id, ok);
    if let Some(row) = g.apps.get_mut(i) {
        row.state = if ok { RowState::Ok } else { RowState::Failed };
        row.error = error.clone();
        row.fail_count = fails;
    }
    if let Some((done, total)) = g.progress {
        g.progress = Some((done + 1, total));
    }
    let detail = match error {
        Some(e) => format!(" – {e}"),
        None if reboot => " – Neustart nötig".to_string(),
        None => String::new(),
    };
    g.log(format!(
        "{} [{}] {} {} {arrow} {to}{detail}",
        if ok { "OK     " } else { "FEHLER " },
        up.source.label(),
        up.name,
        up.version
    ));
    if fails >= FAIL_HINT_AFTER {
        g.log(format!(
            "Tipp: {} ist jetzt {fails}× hintereinander fehlgeschlagen – über „…“ ausschließen?",
            up.name
        ));
    }

    if ok && arrow == "↓" {
        let saved = Config::modify(|cfg| {
            if !cfg.is_excluded(&up.id) {
                cfg.exclude.push(up.id.clone());
            }
        });
        match saved {
            Ok(_) => {
                if let Some(row) = g.apps.get_mut(i) {
                    row.excluded = true;
                    row.selected = false;
                }
                g.log(format!(
                    "{} bleibt jetzt auf dieser Version und wird nicht mehr aktualisiert (rückgängig: „…“ → Wieder einschließen).",
                    up.name
                ));
            }
            Err(e) => g.log(format!(
                "Achtung: {} konnte nicht ausgeschlossen werden ({e:#}) – beim nächsten Update kommt wieder die neueste Version.",
                up.name
            )),
        }
    }
}

/// Aktualisiert eine Zeile im eigenen Prozess (winget, Office – bzw. alles, wenn wir Admin sind).
fn upgrade_row(s: &State, ctx: &egui::Context, i: usize, up: &Upgrade, target: Option<String>) -> bool {
    let to = target.clone().unwrap_or_else(|| up.available.clone());
    begin_row(s, ctx, i, up);

    let result = engine::ausfuehren(up, target.as_deref(), true);
    let result = result.map_err(|e| format!("{e:#}"));
    let ok = result.is_ok();
    finish_row(&mut lock(s), i, up, &to, result);
    ok
}

type Item = (usize, Upgrade, Option<String>);

/// Der Teil mit Administratorrechten hat kein Ergebnis zurückgegeben.
const NO_RESULT: &str = "Kein Ergebnis erhalten – bitte erneut versuchen";

/// Ergebnis der Windows-Updates eintragen. Gibt (erfolgreich, fehlgeschlagen) zurück.
fn apply_windows_result(g: &mut Shared, result: Result<winupdate::InstallSummary, String>) -> (usize, usize) {
    let (mut ok, mut failed) = (0, 0);
    match result {
        Ok(sum) => {
            for r in &sum.results {
                g.log(format!("Windows {}", r.line()));
                if r.code == 2 {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
            // Erfolgreich installierte aus der Liste nehmen, den Rest (auch nicht gewählte) stehen lassen.
            g.win
                .retain(|u| !sum.results.iter().any(|r| r.code == 2 && r.title == u.title));
            let Shared { win, win_optional, .. } = g;
            win_optional.retain(|id| win.iter().any(|u| &u.id == id));
        }
        Err(e) => {
            failed += 1;
            g.log(format!("Fehler bei Windows Update: {e}"));
        }
    }
    if let Some((done, total)) = g.progress {
        g.progress = Some((done + 1, total));
    }
    (ok, failed)
}

/// Führt die Admin-Teile (Chocolatey, Windows Update) mit EINER UAC-Abfrage aus.
/// Gibt (erfolgreich, fehlgeschlagen) zurück.
fn run_elevated_part(s: &State, ctx: &egui::Context, items: &[Item], windows: &WinChoice) -> (usize, usize) {
    {
        let mut g = lock(s);
        for (i, _, _) in items {
            if let Some(row) = g.apps.get_mut(*i) {
                row.state = RowState::Running;
                row.error = None;
            }
        }
        g.busy = Some(crate::kern::text::confirm_uac(
            "danach laufen Chocolatey- und Windows-Updates",
        ));
    }
    ctx.request_repaint();

    // Nicht vorhersagbarer Name; der Admin-Teil legt die Datei selbst neu an (create_new).
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let result_file = crate::win::daten::ablage::eingerichtet()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("update-agent-{}-{nonce}.json", std::process::id()));
    let specs: Vec<String> = items
        .iter()
        .map(|(_, up, target)| match target {
            Some(v) if *v != up.available => format!("{}={v}", up.id),
            _ => up.id.clone(),
        })
        .collect();
    let outcome =
        crate::win::agent::installer::run_elevated(&crate::win::agent::elevated::args(&specs, windows, &result_file));
    let report: Option<crate::win::agent::elevated::Report> = std::fs::read_to_string(&result_file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let _ = std::fs::remove_file(&result_file);

    let mut g = lock(s);
    let (mut ok, mut failed) = (0, 0);
    match (outcome, report) {
        (Err(e), _) => {
            // UAC abgebrochen: nichts ist passiert – Zeilen zurücksetzen, nicht als Fehler zählen.
            for (i, _, _) in items {
                if let Some(row) = g.apps.get_mut(*i) {
                    row.state = RowState::Idle;
                }
            }
            if let Some((done, total)) = g.progress {
                g.progress = Some((done + items.len() + usize::from(!windows.is_empty()), total));
            }
            g.log(format!("Chocolatey- und Windows-Updates übersprungen: {e:#}"));
        }
        (Ok(_), None) => {
            for (i, up, target) in items {
                let to = target.clone().unwrap_or_else(|| up.available.clone());
                finish_row(&mut g, *i, up, &to, Err(NO_RESULT.into()));
                failed += 1;
            }
            if !windows.is_empty() {
                failed += apply_windows_result(&mut g, Err(NO_RESULT.into())).1;
            }
        }
        (Ok(_), Some(report)) => {
            if let Some(msg) = &report.restore {
                g.log(msg.clone());
            }
            for (i, up, target) in items {
                let to = target.clone().unwrap_or_else(|| up.available.clone());
                let r = report.items.iter().find(|r| r.id.eq_ignore_ascii_case(&up.id));
                let result = match r {
                    Some(r) => r.outcome(),
                    None => Err("Nicht ausgeführt".into()),
                };
                let item_ok = result.is_ok();
                finish_row(&mut g, *i, up, &to, result);
                if item_ok {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
            if !windows.is_empty() {
                let result = match (report.windows, report.windows_error) {
                    (Some(sum), _) => Ok(sum),
                    (None, Some(e)) => Err(e),
                    (None, None) => Err("Nicht ausgeführt".into()),
                };
                let (o, f) = apply_windows_result(&mut g, result);
                ok += o;
                failed += f;
            }
        }
    }
    drop(g);
    ctx.request_repaint();
    (ok, failed)
}

/// Lädt im Hintergrund die verfügbaren Versionen einer Zeile.
fn load_versions(s: &State, ctx: &egui::Context, up: Upgrade) {
    let (s, ctx) = (s.clone(), ctx.clone());
    thread::spawn(move || {
        let result = apps::list_versions(&up);
        let mut g = lock(&s);
        let err = result.as_ref().err().map(|e| format!("{e:#}"));
        if let Some(row) = g.apps.iter_mut().find(|r| r.up.id == up.id) {
            row.loading_versions = false;
            row.versions = Some(result.unwrap_or_default());
        }
        if let Some(e) = err {
            g.log(format!("Versionen von {} nicht abrufbar: {e}", up.name));
        }
        ctx.request_repaint();
    });
}

/// Auswahl „Windows-Updates mitinstallieren“ nach einer Suche: eine bewusste Abwahl bleibt bestehen,
/// solange keine neuen Updates hinzukommen.
fn win_selection_after_search(selected: bool, old: &[winupdate::WinUpdate], new: &[winupdate::WinUpdate]) -> bool {
    let known = |u: &winupdate::WinUpdate| old.iter().any(|o| o.kb == u.kb && o.title == u.title);
    match new {
        [] => false,
        _ if old.is_empty() || new.iter().any(|u| !known(u)) => true,
        _ => selected,
    }
}

/// Holt die prozessübergreifende Installations-Sperre oder meldet, dass schon etwas läuft.
pub(crate) fn acquire_work_lock(s: &State) -> Option<sys::WorkLock> {
    let work = sys::WorkLock::try_acquire();
    if work.is_none() {
        lock(s).log(sys::BUSY_ELSEWHERE);
    }
    work
}

/// Benachrichtigung nach einer Installation, falls das Fenster nicht offen ist.
fn notify_finished(s: &State, ok: usize, failed: usize) {
    let (visible, reboot) = {
        let g = lock(s);
        (win::is_visible(g.hwnd), g.reboot_pending)
    };
    if visible || ok + failed == 0 {
        return;
    }
    let title = if failed == 0 {
        format!("{} installiert", crate::kern::text::count(ok, "Update"))
    } else {
        format!("{ok} installiert, {failed} fehlgeschlagen")
    };
    let body = if reboot {
        "Bitte neu starten, damit die Updates fertig werden."
    } else if failed > 0 {
        "Details im Update-Agent-Fenster unter „Verlauf“."
    } else {
        "Alles erledigt."
    };
    notify::toast(&title, body);
}

/// Führt eine Liste von Zeilen aus: Benutzer-Teile direkt, Admin-Teile gesammelt
/// mit einer UAC-Abfrage. Gibt (erfolgreich, fehlgeschlagen) zurück.
fn run_items(s: &State, ctx: &egui::Context, admin: bool, todo: Vec<Item>, windows: WinChoice) -> (usize, usize) {
    let cfg = match Config::load() {
        Ok(cfg) => cfg,
        Err(e) => {
            lock(s).log(format!("Installation abgebrochen, Einstellungen nicht lesbar: {e:#}"));
            return (0, 1);
        }
    };
    if let Some((_, u, _)) = todo
        .iter()
        .find(|(_, u, ziel)| cfg.automation.blockiert(&u.id, ziel.as_deref().unwrap_or(&u.available)))
    {
        lock(s).log(format!(
            "Auswahl enthält eine gesperrte Version von {}. Bitte Auswahl ändern.",
            u.id
        ));
        return (0, 1);
    }
    let want_windows = !windows.is_empty();
    let (elevated, direct): (Vec<Item>, Vec<Item>) = todo
        .into_iter()
        .partition(|(_, up, _)| !admin && up.source.needs_admin());

    // Läuft die Oberfläche selbst als Admin, gibt es keinen Admin-Teil – Wiederherstellungspunkt hier anlegen.
    if admin && (want_windows || direct.iter().any(|(_, up, _)| up.source.needs_admin())) {
        set_busy(s, ctx, "Wiederherstellungspunkt wird angelegt …");
        if let Some(msg) = crate::win::system::restore::before_updates(&Config::load().unwrap_or_default()) {
            lock(s).log(msg);
        }
    }

    let (mut ok, mut failed) = (0, 0);
    for (i, up, target) in direct {
        if upgrade_row(s, ctx, i, &up, target) {
            ok += 1;
        } else {
            failed += 1;
        }
    }

    if admin && want_windows {
        set_busy(s, ctx, "Windows-Updates werden installiert (kann lange dauern) …");
        let result = winupdate::install(&windows).map_err(|e| format!("{e:#}"));
        let (o, f) = apply_windows_result(&mut lock(s), result);
        ok += o;
        failed += f;
    } else if !elevated.is_empty() || want_windows {
        let (o, f) = run_elevated_part(s, ctx, &elevated, &windows); // als Admin ist windows hier leer
        ok += o;
        failed += f;
    }
    (ok, failed)
}

fn finish_install(s: &State, ok: usize, failed: usize) {
    let reboot = ps::reboot_pending();
    {
        let mut g = lock(s);
        g.refresh_reboot(reboot);
        g.notified_total = g.pending_total();
        g.log(format!("Fertig: {ok} erfolgreich, {failed} fehlgeschlagen."));
        if failed > 0 {
            g.note_problem(format!("{} fehlgeschlagen", crate::kern::text::count(failed, "Update")));
        }
    }
    notify_finished(s, ok, failed);
}

pub(crate) fn install(s: &State, ctx: &egui::Context, admin: bool) -> bool {
    install_with(s, ctx, admin, true)
}

/// Wie `install`; mit `windows = false` bleiben Windows-Updates aus, ohne das Häkchen zu ändern.
pub(crate) fn install_with(s: &State, ctx: &egui::Context, admin: bool, windows: bool) -> bool {
    let Some(_work) = acquire_work_lock(s) else {
        return false;
    };
    let (todo, want_windows) = {
        let mut g = lock(s);
        let todo: Vec<Item> = g
            .apps
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected && r.pending())
            .map(|(i, r)| (i, r.up.clone(), r.target.clone()))
            .collect();
        let want_windows = if windows { g.win_choice() } else { WinChoice::default() };
        g.progress = Some((0, todo.len() + usize::from(!want_windows.is_empty())));
        (todo, want_windows)
    };
    let (ok, failed) = run_items(s, ctx, admin, todo, want_windows);
    finish_install(s, ok, failed);
    ok > 0 && failed == 0
}

/// Ein einzelnes Programm aktualisieren (aus dem Tray-Untermenü).
pub(crate) fn install_one(s: &State, ctx: &egui::Context, admin: bool, id: &str) {
    let Some(_work) = acquire_work_lock(s) else {
        return;
    };
    let found: Option<Item> = {
        let g = lock(s);
        g.apps
            .iter()
            .position(|r| r.up.id == id)
            .map(|i| (i, g.apps[i].up.clone(), g.apps[i].target.clone()))
    };
    let Some(item) = found else {
        return;
    };
    let (ok, failed) = run_items(s, ctx, admin, vec![item], WinChoice::default());
    finish_install(s, ok, failed);
}

impl App {
    fn refresh_schedule_status(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.plan_vorhanden = None;
        self.plan = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(crate::win::agent::schedule::read());
            ctx.request_repaint();
        });
    }

    /// Ausschluss ändern: frisch laden, ändern, atomar speichern. Ist die Datei beschädigt,
    /// wird sie nicht überschrieben, sondern ein Fehler gemeldet.
    fn toggle_exclude(&mut self, id: &str, exclude: bool) {
        let result = Config::modify(|cfg| {
            if exclude {
                if !cfg.is_excluded(id) {
                    cfg.exclude.push(id.to_string());
                }
            } else {
                cfg.exclude.retain(|e| !e.eq_ignore_ascii_case(id));
            }
        });
        let mut g = lock(&self.s);
        match result {
            Ok(cfg) => {
                self.cfg = cfg;
                if let Some(row) = g.apps.iter_mut().find(|r| r.up.id == id) {
                    row.excluded = exclude || row.version_gesperrt;
                    row.selected = !row.excluded && row.state != RowState::Ok;
                }
                g.log(if exclude {
                    format!("{id} wird nicht mehr aktualisiert (ausgeschlossen).")
                } else {
                    format!("{id} wird wieder aktualisiert.")
                });
            }
            Err(e) => g.log(format!("Ausschluss nicht gespeichert: {e:#}")),
        }
    }

    fn relaunch_as_admin(&mut self) {
        let exe = std::env::current_exe().unwrap_or_default();
        let script = format!(
            "Start-Process -FilePath '{}' -ArgumentList 'gui' -Verb RunAs",
            exe.display().to_string().replace('\'', "''")
        );
        // Sperre freigeben, damit die neue (Admin-)Instanz starten darf.
        win::release_instance();
        match ps::run(&script) {
            Ok(_) => {
                tray::remove();
                std::process::exit(0);
            }
            Err(_) => {
                win::existing_instance(false); // Sperre wieder übernehmen
                lock(&self.s).log("Neustart als Administrator abgebrochen");
            }
        }
    }
}

/// Eine Tabellenzeile: Auswahl · Name · Version · Status · Menü.
/// Spaltenköpfe der Programmliste (passend zu den sechs Spalten von `draw_row`).
pub(crate) fn draw_header(ui: &mut egui::Ui) {
    ui.label("");
    for title in ["Name", "Quelle", "Version", "Status", "Aktion"] {
        ui.label(RichText::new(title).strong().small());
    }
    ui.end_row();
}

fn draw_row(ui: &mut egui::Ui, row: &mut AppRow, admin: bool, busy: bool, acts: &mut RowActions) {
    let elevate = row.needs_elevation(admin);

    if ui
        .add_enabled(!busy && row.pending(), egui::Checkbox::without_text(&mut row.selected))
        .changed()
    {
        row.user_choice = true;
    }

    // Name, Quelle
    let name = RichText::new(&row.up.name);
    ui.label(if row.excluded { name.weak() } else { name })
        .on_hover_text(&row.up.id);
    ui.label(RichText::new(row.up.source.label()).weak());

    // Version: installiert → Ziel (mit Pfeil), ggf. Auswahl
    ui.horizontal(|ui| {
        let to = row.target_version().to_string();
        ui.label(RichText::new(&row.up.version).weak());
        ui.label(arrow_text(&row.up.version, &to));
        match &row.versions {
            Some(vs) if !vs.is_empty() => {
                let mut picked: Option<String> = None;
                ui.add_enabled_ui(!busy, |ui| {
                    egui::ComboBox::from_id_salt(("ver", &row.up.id))
                        .selected_text(&to)
                        .height(300.0)
                        .show_ui(ui, |ui| {
                            for v in vs {
                                let latest = if *v == row.up.available { "  (neueste)" } else { "" };
                                let label = format!("{}  {v}{latest}", apps::arrow(&row.up.version, v));
                                if ui.selectable_label(*v == to, label).clicked() {
                                    picked = Some(v.clone());
                                }
                            }
                        });
                });
                if let Some(v) = picked {
                    row.target = (v != row.up.available).then_some(v);
                    if row.pending() {
                        row.selected = true;
                        row.user_choice = true;
                    }
                }
            }
            _ => {
                ui.label(&to);
                if row.loading_versions {
                    spinner(ui, 12.0);
                } else if row.versions.as_ref().is_some_and(Vec::is_empty) {
                    ui.label(RichText::new("(keine weiteren Versionen)").weak().small());
                }
            }
        }
    });

    // Status
    match row.state {
        RowState::Running => {
            spinner(ui, 14.0);
        }
        RowState::Ok => {
            ui.label(RichText::new("✓ aktualisiert").color(GREEN));
        }
        RowState::Failed => {
            let r = ui.label(RichText::new("✗ fehlgeschlagen").color(ui.visuals().error_fg_color));
            if let Some(e) = &row.error {
                r.on_hover_text(e);
            }
        }
        RowState::Idle if row.version_gesperrt => {
            ui.label(RichText::new("Version gesperrt").weak())
                .on_hover_text("Unter Ausschlüsse kannst du diese Version freigeben.");
        }
        RowState::Idle if row.excluded => {
            ui.label(RichText::new("ausgeschlossen").weak());
        }
        RowState::Idle if row.fail_count >= FAIL_HINT_AFTER => {
            ui.label(RichText::new(format!("{}× fehlgeschlagen", row.fail_count)).color(ORANGE))
                .on_hover_text(
                    "Dieses Update ist mehrmals fehlgeschlagen und wird nicht mehr automatisch ausgewählt. Tipp: über „…“ ausschließen.",
                );
        }
        RowState::Idle if elevate => {
            ui.label(RichText::new("Admin").weak())
                .on_hover_text("Beim Installieren fragt Windows einmal nach Administratorrechten.");
        }
        RowState::Idle => {
            ui.label("");
        }
    }

    // Zeilen-Menü
    ui.add_enabled_ui(!busy, |ui| {
        ui.menu_button("…", |ui| {
            if row.version_gesperrt {
                ui.label("Freigabe unter Ausschlüsse → Einzelne Programmversionen sperren");
                return;
            }
            if row.versions.is_none()
                && !row.loading_versions
                && ui.button("Andere Version wählen (auch älter) …").clicked()
            {
                row.loading_versions = true;
                acts.load_versions = Some(row.up.clone());
                ui.close();
            }
            if row.target.is_some() && ui.button("Wieder neueste Version verwenden").clicked() {
                row.target = None;
                ui.close();
            }
            let label = if row.excluded {
                "Wieder einschließen"
            } else {
                "Von Updates ausschließen"
            };
            if ui.button(label).clicked() {
                acts.toggle_exclude = Some((row.up.id.clone(), !row.excluded));
                ui.close();
            }
        })
        .response
        .on_hover_text("Weitere Aktionen");
    });

    ui.end_row();
}

/// Hinweiszeile mit Text und einem Knopf, umbricht bei schmalem Fenster.
fn banner(ui: &mut egui::Ui, text: &str, add_button: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(ui.visuals().warn_fg_color.gamma_multiply(0.12))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).color(ui.visuals().warn_fg_color));
                add_button(ui);
            });
        });
}

/// Datei oder Ordner im Explorer öffnen (fester Pfad zu explorer.exe).
fn open_path(path: &std::path::Path) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let _ = std::process::Command::new(format!(r"{windir}\explorer.exe"))
        .arg(path)
        .spawn();
}

/// Farbiger Pfeil: ↑ grün (Update), ↓ orange (Downgrade), = grau (gleiche Version).
fn arrow_text(from: &str, to: &str) -> RichText {
    let a = apps::arrow(from, to);
    let color = match a {
        "↑" => GREEN,
        "↓" => ORANGE,
        _ => Color32::GRAY,
    };
    RichText::new(a).color(color).strong()
}

/// Kleine Win32-Hilfen (Fenster zeigen/verstecken, Einzelinstanz, Konsole).
pub(crate) mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> isize;
        fn CloseHandle(h: isize) -> i32;
        fn GetLastError() -> u32;
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
        fn SetStdHandle(id: u32, handle: isize) -> i32;
    }

    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const ERROR_ALREADY_EXISTS: u32 = 183;

    static MUTEX: AtomicIsize = AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
        match cc.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    pub fn show(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }

    pub fn hide(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }

    /// Ist das Fenster sichtbar und nicht minimiert? (Ohne Fenster: nein.)
    pub fn is_visible(hwnd: isize) -> bool {
        hwnd != 0 && unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
    }

    /// Läuft schon eine Instanz? Dann deren Fenster nach vorn holen und `true` zurückgeben.
    pub fn existing_instance(focus: bool) -> bool {
        let name = wide("Local\\UpdateAgentGui");
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if h != 0 {
                    CloseHandle(h);
                }
                let title = wide(super::TITLE);
                let other = FindWindowW(std::ptr::null(), title.as_ptr());
                if focus && other != 0 {
                    show(other);
                }
                return true;
            }
            MUTEX.store(h, Ordering::SeqCst);
        }
        false
    }

    pub fn release_instance() {
        let h = MUTEX.swap(0, Ordering::SeqCst);
        if h != 0 {
            unsafe {
                CloseHandle(h);
            }
        }
    }

    /// Bei Doppelklick öffnet Windows ein Konsolenfenster – das schließen wir wieder,
    /// aber nur, wenn die Konsole uns allein gehört (nicht, wenn aus einem Terminal gestartet).
    pub fn detach_console() {
        unsafe {
            let mut pids = [0u32; 4];
            if GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) == 1 && FreeConsole() != 0 {
                // Die Standard-Handles zeigen jetzt ins Leere bzw. – sobald die Nummern
                // wiederverwendet werden – auf fremde Objekte. `Command::spawn` würde sie an
                // Kindprozesse vererben und mit os error 6/50 scheitern (z. B. Start der
                // installierten Version, winget/choco-Updates). NULL = "kein Handle".
                for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                    SetStdHandle(id, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_keeps_users_choice() {
        // Abgewählt vom Nutzer: bleibt abgewählt (#11).
        assert!(!tray_selection(false, true, true, 0));
        // Vom Nutzer angehakt, obwohl es zuletzt fehlschlug: bleibt angehakt.
        assert!(tray_selection(true, true, true, 5));
        // Nicht angefasst: Vorauswahl, wiederholt fehlgeschlagene nicht.
        assert!(tray_selection(false, true, false, 0));
        assert!(!tray_selection(true, true, false, FAIL_HINT_AFTER));
        // Erledigt oder ausgeschlossen: nie.
        assert!(!tray_selection(true, false, true, 0));
    }

    #[test]
    fn win_selection_keeps_deliberate_deselection() {
        let up = |kb: &str| winupdate::WinUpdate {
            title: format!("Update {kb}"),
            kb: kb.into(),
            id: String::new(),
            optional: false,
        };
        let one = || vec![up("KB1")];
        // Erste Suche: ausgewählt.
        assert!(win_selection_after_search(false, &[], &one()));
        // Dieselben Updates wieder gefunden: Abwahl bleibt.
        assert!(!win_selection_after_search(false, &one(), &one()));
        assert!(win_selection_after_search(true, &one(), &one()));
        // Neues Update dazugekommen: wieder ausgewählt.
        assert!(win_selection_after_search(false, &one(), &[up("KB1"), up("KB2")]));
        // Nichts mehr da: nichts ausgewählt.
        assert!(!win_selection_after_search(true, &one(), &[]));
    }

    #[test]
    fn reboot_from_install_survives_registry_refresh() {
        let mut g = Shared::default();
        g.note_install_reboot();
        assert!(g.reboot_pending);
        g.refresh_reboot(false); // Registry meldet nichts – der Installer hat es aber verlangt
        assert!(g.reboot_pending);
    }

    #[test]
    fn registry_reboot_is_taken_over() {
        let mut g = Shared::default();
        g.refresh_reboot(true);
        assert!(g.reboot_pending);
        g.refresh_reboot(false);
        assert!(!g.reboot_pending);
    }

    fn release(v: &str) -> crate::win::agent::selfupdate::Release {
        crate::win::agent::selfupdate::Release {
            version: v.into(),
            manifest: crate::kern::ota::Manifest {
                rollout: 100,
                product: crate::kern::ota::PRODUCT.into(),
                version: v.into(),
                notes: String::new(),
                files: Vec::new(),
            },
        }
    }

    #[test]
    fn agent_update_notifies_once_per_version() {
        use crate::win::agent::selfupdate::Check;
        let mut g = Shared::default();
        assert_eq!(
            g.apply_agent_check(Check::Available(release("0.4.0"))),
            Some("0.4.0".into())
        );
        assert_eq!(g.agent_update.as_ref().map(|r| r.version.as_str()), Some("0.4.0"));
        assert_eq!(g.apply_agent_check(Check::Available(release("0.4.0"))), None); // schon gemeldet
        assert_eq!(
            g.apply_agent_check(Check::Available(release("0.5.0"))),
            Some("0.5.0".into())
        );
        assert_eq!(g.apply_agent_check(Check::UpToDate), None);
        assert!(g.agent_update.is_none());
    }

    #[test]
    fn not_configured_is_noted_once_not_spammed() {
        use crate::win::agent::selfupdate::Check;
        let mut g = Shared::default();
        g.apply_agent_check(Check::NotConfigured);
        g.apply_agent_check(Check::NotConfigured);
        assert_eq!(g.agent_update_note.as_deref(), Some(crate::kern::ota::NOT_CONFIGURED));
        assert_eq!(g.log.iter().filter(|l| l.contains("nicht eingerichtet")).count(), 1);
    }

    #[test]
    fn agent_update_waits_for_running_installation() {
        // Die Sperre hält ein ANDERER Thread (wie ein anderer Prozess) – derselbe Thread dürfte den
        // Mutex erneut belegen, dann wäre der Test aussagelos.
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let holder = thread::spawn(move || {
            let _lock = sys::WorkLock::try_acquire().expect("Sperre im Test frei");
            held_tx.send(()).unwrap();
            let _ = done_rx.recv();
        });
        held_rx.recv().unwrap();
        let s = State::default();
        lock(&s).agent_update = Some(release("9.9.9"));
        update_agent(&s, &egui::Context::default(), false);
        let g = lock(&s);
        assert!(
            g.log.iter().any(|l| l.contains(sys::BUSY_ELSEWHERE)),
            "Verlauf: {:?}",
            g.log
        );
        assert!(!g.relaunch_installed);
        drop(g);
        done_tx.send(()).unwrap();
        holder.join().unwrap();
    }

    #[test]
    fn should_restart_only_when_idle_and_newer() {
        assert!(should_restart(Some("0.5.1"), "0.5.0", false));
        assert!(!should_restart(Some("0.5.1"), "0.5.0", true));
        assert!(!should_restart(Some("0.5.0"), "0.5.0", false));
        assert!(!should_restart(None, "0.5.0", false));
        assert!(!should_restart(Some("0.4.9"), "0.5.0", false));
    }

    #[test]
    fn agent_checks_do_not_pile_up() {
        let mut g = Shared::default();
        assert!(g.try_begin_agent_check());
        assert!(!g.try_begin_agent_check()); // zweite Suche (F5) startet keine zweite Prüfung
        g.end_agent_check();
        assert!(g.try_begin_agent_check());
    }
}
