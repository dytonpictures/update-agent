//! Kleine grafische Oberfläche (egui/eframe). Das Tray-Schnellmenü liegt in `tray.rs`.

use crate::apps::{self, Upgrade};
use crate::store::{self, Config};
use crate::winupdate::{self, WinUpdate};
use crate::{autostart, notify, ps, sys, tray};
use eframe::egui::{self, Color32, RichText};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub(crate) const TITLE: &str = "Update-Agent";
/// Wie oft im Hintergrund nach Updates gesucht wird.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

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
    pub busy: Option<String>,
    pub searched: bool,
    pub searching_apps: bool,
    pub searching_win: bool,
    /// Uhrzeit der letzten abgeschlossenen Suche.
    pub last_search: Option<String>,
    /// Fortschritt der laufenden Installation (erledigt, gesamt).
    pub progress: Option<(usize, usize)>,
    pub apps: Vec<AppRow>,
    pub win: Vec<WinUpdate>,
    pub win_selected: bool,
    pub log: Vec<String>,
    pub reboot_pending: bool,
    pub choco: bool,
    pub office: bool,
    /// Fenster-Handle, um zu prüfen, ob das Fenster sichtbar ist (für Benachrichtigungen).
    pub hwnd: isize,
    /// Anzahl offener Updates bei der letzten Benachrichtigung (keine Wiederholungen).
    pub notified_total: usize,
    /// Installation fertig: installierte Version starten und diese Kopie beenden.
    pub relaunch_installed: bool,
    /// Deinstallation fertig: Programm beenden.
    pub exit_requested: bool,
}

impl Shared {
    pub fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        store::log(&msg);
        let ts = chrono::Local::now().format("%H:%M:%S");
        self.log.push(format!("{ts}  {msg}"));
        // Im Dauerbetrieb (Tray) nicht endlos wachsen; die Logdatei behält alles.
        if self.log.len() > 500 {
            self.log.drain(..100);
        }
    }

    /// Offene Updates: nicht ausgeschlossene Programme + Windows-Updates.
    pub fn pending_total(&self) -> usize {
        self.apps.iter().filter(|r| r.pending()).count() + self.win.len()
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

const SCHED_UNKNOWN: u8 = 0;
const SCHED_NO: u8 = 1;
const SCHED_YES: u8 = 2;

/// Seiten der Navigation (Baum links).
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Updates,
    History,
    General,
    Schedule,
    Exclusions,
    About,
}

pub struct App {
    s: State,
    cfg: Config,
    admin: bool,
    sched_time: String,
    /// `None` = täglich, sonst Wochentag für schtasks (MON, TUE, …).
    sched_day: Option<&'static str>,
    /// Ist der geplante Task eingerichtet? (SCHED_UNKNOWN/NO/YES – im Hintergrund abgefragt,
    /// damit schtasks die Oberfläche nicht blockiert.)
    sched_status: Arc<std::sync::atomic::AtomicU8>,
    new_exclude: String,
    autostart: bool,
    hwnd: isize,
    tray_hint_shown: bool,
    page: Page,
    /// Offener Installations-Dialog
    install_form: Option<InstallForm>,
    /// Offene Rückfrage "Wirklich deinstallieren?"
    confirm_uninstall: bool,
    /// Installierte Version (beim Start ermittelt), `None` = nicht installiert.
    installed: Option<String>,
    /// Läuft gerade die installierte EXE?
    running_installed: bool,
}

/// Eingaben im Dialog "Auf diesem PC installieren".
struct InstallForm {
    autostart: bool,
    start_menu: bool,
    schedule: bool,
    time: String,
    day: Option<&'static str>,
}

impl Default for InstallForm {
    fn default() -> Self {
        Self {
            autostart: true,
            start_menu: true,
            schedule: false,
            time: "03:00".into(),
            day: None,
        }
    }
}

/// Startet das Fenster. Mit `start_in_tray` bleibt es zunächst unsichtbar.
pub fn run(start_in_tray: bool) -> anyhow::Result<()> {
    // Eine heruntergeladene Kopie soll auch starten können, wenn die installierte Version
    // gerade im Tray läuft – sonst könnte man sie nicht über das Fenster aktualisieren.
    let foreign_copy = !sys::running_installed() && sys::installed_exe().exists();
    if !foreign_copy && win::focus_existing_instance() {
        return Ok(());
    }
    win::detach_console();

    let icon = egui::IconData {
        rgba: icon_rgba(32, false),
        width: 32,
        height: 32,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(Arc::new(icon))
            .with_visible(!start_in_tray)
            .with_inner_size([820.0, 640.0])
            .with_min_inner_size([560.0, 420.0]),
        // Fenstergröße/-position und aufgeklappte Bereiche merken.
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
        .map_err(|e| anyhow::anyhow!("GUI-Fehler: {e}"))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_symbol_font(&ctx);
        let app = Self {
            s: State::default(),
            cfg: Config::load().unwrap_or_default(),
            admin: ps::is_admin(),
            sched_time: "03:00".into(),
            sched_day: None,
            sched_status: Arc::new(std::sync::atomic::AtomicU8::new(SCHED_UNKNOWN)),
            new_exclude: String::new(),
            autostart: autostart::is_enabled(),
            hwnd: win::hwnd(cc).unwrap_or(0),
            tray_hint_shown: false,
            page: Page::Updates,
            install_form: None,
            confirm_uninstall: false,
            installed: crate::installer::installed_version(),
            running_installed: sys::running_installed(),
        };
        lock(&app.s).hwnd = app.hwnd;

        // Ohne Fenster-Handle könnten wir das Fenster nicht zurückholen – dann kein Tray.
        if app.hwnd != 0 {
            let env = tray::Env {
                s: app.s.clone(),
                ctx: ctx.clone(),
                admin: app.admin,
                hwnd: app.hwnd,
            };
            if let Err(e) = tray::install(env) {
                lock(&app.s).log(format!("Tray-Symbol nicht verfügbar: {e:#}"));
            }
        }

        start_job(&app.s, &ctx, app.admin, search); // beim Start direkt suchen

        // Regelmäßige Suche im Hintergrund.
        let (s, ctx2, admin) = (app.s.clone(), ctx.clone(), app.admin);
        thread::spawn(move || loop {
            thread::sleep(CHECK_INTERVAL);
            start_job(&s, &ctx2, admin, search); // läuft schon etwas, wird diese Runde übersprungen
        });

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
    thread::spawn(move || {
        // Stürzt eine Aufgabe ab, bleibt die Oberfläche bedienbar ("beschäftigt" wird zurückgesetzt).
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&s, &ctx, admin)));
        let mut g = lock(&s);
        if result.is_err() {
            g.log("Interner Fehler bei der Aufgabe – Details stehen im Log. Bitte erneut versuchen.");
        }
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
    lock(s).busy = Some(msg.to_string());
    ctx.request_repaint();
}

pub(crate) fn search(s: &State, ctx: &egui::Context, _admin: bool) {
    {
        let mut g = lock(s);
        g.searching_apps = true;
        g.searching_win = true;
    }
    set_busy(s, ctx, "Suche Programm-Updates …");
    // Ist die Konfiguration beschädigt, kennen wir die Ausschlüsse nicht –
    // dann nichts vorauswählen, damit nichts Ausgeschlossenes installiert wird.
    let (cfg, cfg_ok) = match Config::load() {
        Ok(c) => (c, true),
        Err(e) => {
            lock(s).log(format!("Konfiguration beschädigt – nichts vorausgewählt: {e:#}"));
            (Config::default(), false)
        }
    };
    let found = apps::find(&cfg);
    let fails = store::failure_counts();
    {
        let mut g = lock(s);
        for e in &found.errors {
            g.log(format!("Fehler: {e}"));
        }
        g.choco = found.choco_available;
        g.office = found.office_available;
        let old = std::mem::take(&mut g.apps);
        g.apps = found
            .upgrades
            .into_iter()
            .map(|up| {
                let excluded = cfg.is_excluded(&up.id);
                let fail_count = fails.get(&up.id).copied().unwrap_or(0);
                let mut row = AppRow {
                    // Wiederholt fehlschlagende Updates nicht automatisch erneut vorauswählen.
                    selected: cfg_ok && !excluded && fail_count < FAIL_HINT_AFTER,
                    excluded,
                    up,
                    state: RowState::Idle,
                    target: None,
                    versions: None,
                    loading_versions: false,
                    error: None,
                    fail_count,
                };
                // Auswahl und gewählte Version behalten, solange sich am Paket nichts geändert hat.
                if let Some(prev) = old.iter().find(|p| {
                    p.up.id == row.up.id
                        && p.up.version == row.up.version
                        && p.up.available == row.up.available
                        && p.state != RowState::Ok
                }) {
                    row.selected = prev.selected && !excluded;
                    row.target = prev.target.clone();
                    row.versions = prev.versions.clone();
                }
                row
            })
            .collect();
        g.searching_apps = false;
        let n = g.apps.len();
        g.log(format!("{n} Programm-Update(s) gefunden"));
    }
    ctx.request_repaint();

    set_busy(s, ctx, "Suche Windows-Updates …");
    let result = winupdate::search();
    let reboot = ps::reboot_pending();
    let mut g = lock(s);
    match result {
        Ok(ups) => {
            g.log(format!("{} Windows-Update(s) gefunden", ups.len()));
            g.win_selected = !ups.is_empty();
            g.win = ups;
        }
        Err(e) => g.log(format!("Fehler bei Windows Update: {e:#}")),
    }
    g.searching_win = false;
    g.reboot_pending = reboot;
    g.searched = true;
    g.last_search = Some(chrono::Local::now().format("%H:%M").to_string());

    // Benachrichtigen, wenn neue Updates da sind und das Fenster nicht offen ist.
    let total = g.pending_total();
    let notify_now = total > g.notified_total && !win::is_visible(g.hwnd);
    g.notified_total = total;
    drop(g);
    if notify_now {
        notify::toast(
            &format!("{total} Update(s) verfügbar"),
            "Rechtsklick auf das Update-Agent-Symbol zum Installieren.",
        );
    }
}

/// Wählt alle Programme aus (für "Alle installieren" aus dem Tray).
pub(crate) fn select_all(s: &State, _admin: bool, with_windows: bool) {
    let mut g = lock(s);
    for r in g.apps.iter_mut() {
        r.selected = r.pending();
    }
    g.win_selected = with_windows && !g.win.is_empty();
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
fn finish_row(g: &mut Shared, i: usize, up: &Upgrade, to: &str, ok: bool, error: Option<String>) {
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
    let detail = error.map(|e| format!(" – {e}")).unwrap_or_default();
    g.log(format!(
        "{} [{}] {} {} {arrow} {to}{detail}",
        if ok { "OK     " } else { "FEHLER " },
        up.source.label(),
        up.name,
        up.version
    ));
    if fails >= FAIL_HINT_AFTER {
        g.log(format!(
            "Tipp: {} ist jetzt {fails}× hintereinander fehlgeschlagen – über das „…“-Menü ausschließen?",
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
                    "{} wurde nach dem Downgrade von Updates ausgeschlossen (wieder einschließen im Fenster).",
                    up.name
                ));
            }
            Err(e) => g.log(format!(
                "Achtung: {} konnte nicht ausgeschlossen werden ({e:#}) – das nächste Update zieht es wieder hoch.",
                up.name
            )),
        }
    }
}

/// Aktualisiert eine Zeile im eigenen Prozess (winget, Office – bzw. alles, wenn wir Admin sind).
fn upgrade_row(s: &State, ctx: &egui::Context, i: usize, up: &Upgrade, target: Option<String>) -> bool {
    let to = target.clone().unwrap_or_else(|| up.available.clone());
    begin_row(s, ctx, i, up);

    let result = match &target {
        Some(v) if *v != up.available => apps::install_version(up, v, true),
        _ => apps::upgrade(up, true),
    };
    let (ok, error) = match result {
        Ok(true) => (true, None),
        Ok(false) => (false, Some("Der Installer hat einen Fehler gemeldet.".to_string())),
        Err(e) => (false, Some(format!("{e:#}"))),
    };
    finish_row(&mut lock(s), i, up, &to, ok, error);
    ok
}

type Item = (usize, Upgrade, Option<String>);

/// Ergebnis der Windows-Updates eintragen. Gibt (erfolgreich, fehlgeschlagen) zurück.
fn apply_windows_result(g: &mut Shared, result: Result<winupdate::InstallSummary, String>) -> (usize, usize) {
    let (mut ok, mut failed) = (0, 0);
    match result {
        Ok(sum) => {
            for r in &sum.results {
                g.log(format!("Windows [{}] {}", winupdate::code_text(r.code), r.title));
                if r.code == 2 {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
            if sum.results.iter().all(|r| r.code == 2) {
                g.win.clear();
            }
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
fn run_elevated_part(s: &State, ctx: &egui::Context, items: &[Item], windows: bool) -> (usize, usize) {
    {
        let mut g = lock(s);
        for (i, _, _) in items {
            if let Some(row) = g.apps.get_mut(*i) {
                row.state = RowState::Running;
                row.error = None;
            }
        }
        g.busy = Some("Administratorrechte bestätigen – danach laufen Chocolatey-/Windows-Updates …".into());
    }
    ctx.request_repaint();

    let result_file = std::env::temp_dir().join(format!("update-agent-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&result_file);
    let specs: Vec<String> = items
        .iter()
        .map(|(_, up, target)| match target {
            Some(v) if *v != up.available => format!("{}={v}", up.id),
            _ => up.id.clone(),
        })
        .collect();
    let outcome = crate::installer::run_elevated(&crate::elevated::args(&specs, windows, &result_file));
    let report: Option<crate::elevated::Report> = std::fs::read_to_string(&result_file)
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
                g.progress = Some((done + items.len() + usize::from(windows), total));
            }
            g.log(format!("Chocolatey-/Windows-Updates übersprungen: {e:#}"));
        }
        (Ok(_), None) => {
            for (i, up, target) in items {
                let to = target.clone().unwrap_or_else(|| up.available.clone());
                finish_row(&mut g, *i, up, &to, false, Some("Keine Rückmeldung vom Admin-Teil".into()));
                failed += 1;
            }
            if windows {
                failed += apply_windows_result(&mut g, Err("Keine Rückmeldung vom Admin-Teil".into())).1;
            }
        }
        (Ok(_), Some(report)) => {
            for (i, up, target) in items {
                let to = target.clone().unwrap_or_else(|| up.available.clone());
                let r = report.items.iter().find(|r| r.id.eq_ignore_ascii_case(&up.id));
                let (item_ok, error) = match r {
                    Some(r) => (r.ok, r.error.clone()),
                    None => (false, Some("Nicht ausgeführt".into())),
                };
                finish_row(&mut g, *i, up, &to, item_ok, error);
                if item_ok {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
            if windows {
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

/// Holt die prozessübergreifende Installations-Sperre oder meldet, dass schon etwas läuft.
fn acquire_work_lock(s: &State) -> Option<sys::WorkLock> {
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
        format!("{ok} Update(s) installiert")
    } else {
        format!("{ok} installiert, {failed} fehlgeschlagen")
    };
    let body = if reboot {
        "Ein Neustart ist nötig, um die Updates abzuschließen."
    } else if failed > 0 {
        "Details im Update-Agent-Fenster unter „Verlauf“."
    } else {
        "Alles erledigt."
    };
    notify::toast(&title, body);
}

/// Führt eine Liste von Zeilen aus: Benutzer-Teile direkt, Admin-Teile gesammelt
/// mit einer UAC-Abfrage. Gibt (erfolgreich, fehlgeschlagen) zurück.
fn run_items(s: &State, ctx: &egui::Context, admin: bool, todo: Vec<Item>, want_windows: bool) -> (usize, usize) {
    let (elevated, direct): (Vec<Item>, Vec<Item>) =
        todo.into_iter().partition(|(_, up, _)| !admin && up.source.needs_admin());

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
        let result = winupdate::install_all().map_err(|e| format!("{e:#}"));
        let (o, f) = apply_windows_result(&mut lock(s), result);
        ok += o;
        failed += f;
    } else if !elevated.is_empty() || want_windows {
        let (o, f) = run_elevated_part(s, ctx, &elevated, want_windows && !admin);
        ok += o;
        failed += f;
    }
    (ok, failed)
}

fn finish_install(s: &State, ok: usize, failed: usize) {
    let reboot = ps::reboot_pending();
    {
        let mut g = lock(s);
        g.reboot_pending = reboot;
        g.notified_total = g.pending_total();
        g.log(format!("Fertig: {ok} erfolgreich, {failed} fehlgeschlagen."));
    }
    notify_finished(s, ok, failed);
}

pub(crate) fn install(s: &State, ctx: &egui::Context, admin: bool) {
    let Some(_work) = acquire_work_lock(s) else {
        return;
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
        let want_windows = g.win_selected && !g.win.is_empty();
        g.progress = Some((0, todo.len() + usize::from(want_windows)));
        (todo, want_windows)
    };
    let (ok, failed) = run_items(s, ctx, admin, todo, want_windows);
    finish_install(s, ok, failed);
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
    let (ok, failed) = run_items(s, ctx, admin, vec![item], false);
    finish_install(s, ok, failed);
}

impl App {
    /// Fragt im Hintergrund ab, ob der geplante Task existiert.
    fn refresh_schedule_status(&self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering;
        self.sched_status.store(SCHED_UNKNOWN, Ordering::SeqCst);
        let (status, ctx) = (self.sched_status.clone(), ctx.clone());
        thread::spawn(move || {
            let v = if crate::schedule::exists() { SCHED_YES } else { SCHED_NO };
            status.store(v, Ordering::SeqCst);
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
                    row.excluded = exclude;
                    row.selected = !exclude && row.state != RowState::Ok;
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
                win::focus_existing_instance(); // Sperre wieder übernehmen
                lock(&self.s).log("Neustart als Administrator abgebrochen");
            }
        }
    }
}

/// Eine Tabellenzeile: Auswahl · Name · Version · Status · Menü.
fn draw_row(ui: &mut egui::Ui, row: &mut AppRow, admin: bool, busy: bool, acts: &mut RowActions) {
    let elevate = row.needs_elevation(admin);

    ui.add_enabled(!busy && row.pending(), egui::Checkbox::without_text(&mut row.selected));

    // Name + Quelle
    ui.horizontal(|ui| {
        let name = RichText::new(&row.up.name);
        ui.label(if row.excluded { name.weak() } else { name })
            .on_hover_text(format!("{}\nQuelle: {}", row.up.id, row.up.source.label()));
        ui.label(RichText::new(row.up.source.label()).small().weak());
    });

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
                    }
                }
            }
            _ => {
                ui.label(&to);
                if row.loading_versions {
                    ui.add(egui::Spinner::new().size(12.0));
                } else if row.versions.as_ref().is_some_and(Vec::is_empty) {
                    ui.label(RichText::new("(keine weiteren Versionen)").weak().small());
                }
            }
        }
    });

    // Status
    match row.state {
        RowState::Running => {
            ui.add(egui::Spinner::new().size(14.0));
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
        RowState::Idle if row.excluded => {
            ui.label(RichText::new("ausgeschlossen").weak());
        }
        RowState::Idle if row.fail_count >= FAIL_HINT_AFTER => {
            ui.label(RichText::new(format!("{}× fehlgeschlagen", row.fail_count)).color(ORANGE))
                .on_hover_text(
                    "Dieses Update ist mehrmals hintereinander fehlgeschlagen und wird deshalb nicht mehr                      automatisch ausgewählt. Tipp: über das „…“-Menü ausschließen.",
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
            if row.versions.is_none()
                && !row.loading_versions
                && ui.button("Andere Version wählen (auch älter) …").clicked()
            {
                row.loading_versions = true;
                acts.load_versions = Some(row.up.clone());
                ui.close_menu();
            }
            if row.target.is_some() && ui.button("Wieder neueste Version verwenden").clicked() {
                row.target = None;
                ui.close_menu();
            }
            let label = if row.excluded {
                "Wieder einschließen"
            } else {
                "Von Updates ausschließen"
            };
            if ui.button(label).clicked() {
                acts.toggle_exclude = Some((row.up.id.clone(), !row.excluded));
                ui.close_menu();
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

/// Symbol: blauer Kreis mit weißem Pfeil nach unten, optional mit orangem Punkt (RGBA).
pub(crate) fn icon_rgba(size: u32, badge: bool) -> Vec<u8> {
    let s = size as f32;
    let mut v = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // auf ein 32er-Raster normieren
            let fx = (x as f32 + 0.5) / s * 32.0;
            let fy = (y as f32 + 0.5) / s * 32.0;
            let dist = |cx: f32, cy: f32| ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let in_circle = dist(16.0, 16.0) <= 15.0;
            let shaft = (fx - 16.0).abs() < 2.5 && fy > 7.0 && fy < 18.0;
            let head = (16.0..=25.0).contains(&fy) && (fx - 16.0).abs() < 25.0 - fy;
            let px = if badge && dist(25.0, 25.0) <= 6.5 {
                if dist(25.0, 25.0) <= 5.0 { [255, 140, 0, 255] } else { [255, 255, 255, 255] }
            } else if !in_circle {
                [0, 0, 0, 0]
            } else if shaft || head {
                [255, 255, 255, 255]
            } else {
                [30, 136, 229, 255]
            };
            v.extend_from_slice(&px);
        }
    }
    v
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
    }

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
    pub fn focus_existing_instance() -> bool {
        let name = wide("Local\\UpdateAgentGui");
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if h != 0 {
                    CloseHandle(h);
                }
                let title = wide(super::TITLE);
                let other = FindWindowW(std::ptr::null(), title.as_ptr());
                if other != 0 {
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
            if GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) == 1 {
                FreeConsole();
            }
        }
    }
}
