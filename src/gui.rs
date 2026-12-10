//! Kleine grafische Oberfläche (egui/eframe). Das Tray-Schnellmenü liegt in `tray.rs`.

use crate::apps::{self, Upgrade};
use crate::store::{self, Config};
use crate::winupdate::{self, WinUpdate};
use crate::{autostart, notify, ps, schedule, sys, tray};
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
}

impl AppRow {
    pub fn target_version(&self) -> &str {
        self.target.as_deref().unwrap_or(&self.up.available)
    }

    /// Darf diese Zeile mit den aktuellen Rechten installiert werden?
    fn allowed(&self, admin: bool) -> bool {
        admin || !self.up.source.needs_admin()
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
    /// Fenster-Handle, um zu prüfen, ob das Fenster sichtbar ist (für Benachrichtigungen).
    pub hwnd: isize,
    /// Anzahl offener Updates bei der letzten Benachrichtigung (keine Wiederholungen).
    pub notified_total: usize,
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

pub struct App {
    s: State,
    cfg: Config,
    admin: bool,
    sched_time: String,
    autostart: bool,
    hwnd: isize,
    tray_hint_shown: bool,
}

/// Startet das Fenster. Mit `start_in_tray` bleibt es zunächst unsichtbar.
pub fn run(start_in_tray: bool) -> anyhow::Result<()> {
    if win::focus_existing_instance() {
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
            autostart: autostart::is_enabled(),
            hwnd: win::hwnd(cc).unwrap_or(0),
            tray_hint_shown: false,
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

pub(crate) fn search(s: &State, ctx: &egui::Context, admin: bool) {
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
    {
        let mut g = lock(s);
        for e in &found.errors {
            g.log(format!("Fehler: {e}"));
        }
        g.choco = found.choco_available;
        let old = std::mem::take(&mut g.apps);
        g.apps = found
            .upgrades
            .into_iter()
            .map(|up| {
                let excluded = cfg.is_excluded(&up.id);
                let mut row = AppRow {
                    selected: cfg_ok && !excluded && (admin || !up.source.needs_admin()),
                    excluded,
                    up,
                    state: RowState::Idle,
                    target: None,
                    versions: None,
                    loading_versions: false,
                    error: None,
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

/// Wählt alle installierbaren Programme aus (für "Alle installieren" aus dem Tray).
pub(crate) fn select_all(s: &State, admin: bool, with_windows: bool) {
    let mut g = lock(s);
    for r in g.apps.iter_mut() {
        r.selected = r.pending() && r.allowed(admin);
    }
    g.win_selected = with_windows && !g.win.is_empty();
}

/// Aktualisiert eine Zeile auf ihre Zielversion und protokolliert das Ergebnis.
/// Nach einem Downgrade wird das Programm ausgeschlossen, damit es nicht sofort wieder hochgezogen wird.
/// Gibt `true` bei Erfolg zurück.
fn upgrade_row(s: &State, ctx: &egui::Context, i: usize, up: &Upgrade, target: Option<String>) -> bool {
    let to = target.clone().unwrap_or_else(|| up.available.clone());
    let arrow = apps::arrow(&up.version, &to);
    {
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
    }
    ctx.request_repaint();

    let result = match &target {
        Some(v) if *v != up.available => apps::install_version(up, v, true),
        _ => apps::upgrade(up, true),
    };
    let (ok, error) = match result {
        Ok(true) => (true, None),
        Ok(false) => (false, Some("Der Installer hat einen Fehler gemeldet.".to_string())),
        Err(e) => (false, Some(format!("{e:#}"))),
    };

    let mut g = lock(s);
    if let Some(row) = g.apps.get_mut(i) {
        row.state = if ok { RowState::Ok } else { RowState::Failed };
        row.error = error.clone();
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
    ok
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

pub(crate) fn install(s: &State, ctx: &egui::Context, admin: bool) {
    let Some(_work) = acquire_work_lock(s) else {
        return;
    };
    let (todo, want_windows) = {
        let mut g = lock(s);
        let todo: Vec<(usize, Upgrade, Option<String>)> = g
            .apps
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected && r.pending() && r.allowed(admin))
            .map(|(i, r)| (i, r.up.clone(), r.target.clone()))
            .collect();
        let want_windows = g.win_selected && !g.win.is_empty();
        let steps = todo.len() + usize::from(want_windows && admin);
        g.progress = Some((0, steps));
        (todo, want_windows)
    };

    let (mut ok, mut failed) = (0, 0);
    for (i, up, target) in todo {
        if upgrade_row(s, ctx, i, &up, target) {
            ok += 1;
        } else {
            failed += 1;
        }
    }

    if want_windows && !admin {
        lock(s).log("Windows-Updates übersprungen – dafür als Administrator starten.");
    }
    if want_windows && admin {
        set_busy(s, ctx, "Windows-Updates werden installiert (kann lange dauern) …");
        let result = winupdate::install_all();
        let mut g = lock(s);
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
                g.log(format!("Fehler bei Windows Update: {e:#}"));
            }
        }
        if let Some((done, total)) = g.progress {
            g.progress = Some((done + 1, total));
        }
    }

    let reboot = ps::reboot_pending();
    {
        let mut g = lock(s);
        g.reboot_pending = reboot;
        g.notified_total = g.pending_total();
        g.log(format!("Fertig: {ok} erfolgreich, {failed} fehlgeschlagen."));
    }
    notify_finished(s, ok, failed);
}

/// Ein einzelnes Programm aktualisieren (aus dem Tray-Untermenü).
pub(crate) fn install_one(s: &State, ctx: &egui::Context, admin: bool, id: &str) {
    let Some(_work) = acquire_work_lock(s) else {
        return;
    };
    let found = {
        let g = lock(s);
        g.apps
            .iter()
            .position(|r| r.up.id == id)
            .map(|i| (i, g.apps[i].up.clone(), g.apps[i].target.clone()))
    };
    let result = match found {
        Some((_, up, _)) if up.source.needs_admin() && !admin => {
            lock(s).log(format!("{} braucht Administratorrechte.", up.name));
            None
        }
        Some((i, up, target)) => Some(upgrade_row(s, ctx, i, &up, target)),
        None => None,
    };
    let reboot = ps::reboot_pending();
    {
        let mut g = lock(s);
        g.reboot_pending = reboot;
        g.notified_total = g.pending_total();
    }
    if let Some(ok) = result {
        notify_finished(s, usize::from(ok), usize::from(!ok));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Fenster schließen = in den Tray minimieren.
        if tray::active() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide(self.hwnd);
            if !self.tray_hint_shown {
                self.tray_hint_shown = true;
                lock(&self.s).log("Läuft im Infobereich (Tray) weiter – Rechtsklick auf das Symbol für das Schnellmenü.");
            }
        }

        let mut do_search = false;
        let mut do_install = false;
        let mut do_elevate = false;
        let mut do_reboot = false;
        let mut acts = RowActions::default();

        let s = self.s.clone();
        let mut g = lock(&s);
        let busy = g.busy.is_some();
        let admin = self.admin;

        // F5 = suchen
        if !busy && ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            do_search = true;
        }

        // Kennzahlen für Kopfzeile und Knöpfe
        let pending_total = g.pending_total();
        let selected_count = g
            .apps
            .iter()
            .filter(|r| r.selected && r.pending() && r.allowed(admin))
            .count()
            + if admin && g.win_selected { g.win.len() } else { 0 };
        let needs_admin_count = g.apps.iter().filter(|r| r.pending() && !r.allowed(admin)).count()
            + if admin { 0 } else { g.win.len() };

        // ---------- Kopfzeile ----------
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.heading(TITLE);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if admin {
                        ui.label(RichText::new("● Administrator").color(GREEN));
                    } else {
                        ui.label(RichText::new("Standardbenutzer").weak());
                    }
                });
            });

            // Statuszeile
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if let Some(msg) = &g.busy {
                    ui.add(egui::Spinner::new());
                    ui.label(msg);
                } else if !g.searched {
                    ui.label(RichText::new("Noch nicht gesucht").weak());
                } else if pending_total == 0 {
                    ui.label(RichText::new("✓ Alles aktuell").color(GREEN).strong());
                } else {
                    ui.label(RichText::new(format!("{pending_total} Update(s) verfügbar")).strong());
                }
                if let Some(t) = &g.last_search {
                    ui.label(RichText::new(format!("· zuletzt gesucht {t}")).weak());
                }
            });
            if let Some((done, total)) = g.progress {
                if total > 0 {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .text(format!("{done} von {total}"))
                            .desired_height(14.0),
                    );
                }
            }

            // Aktionen
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = if selected_count > 0 {
                    format!("{selected_count} Update(s) installieren")
                } else {
                    "Installieren".to_string()
                };
                let enabled = !busy && selected_count > 0;
                // Hauptaktion farbig hervorheben (nur wenn klickbar).
                let button = if enabled {
                    egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                        .fill(Color32::from_rgb(30, 136, 229))
                } else {
                    egui::Button::new(RichText::new(label).strong())
                };
                do_install = ui
                    .add_enabled(enabled, button.min_size(egui::vec2(170.0, 26.0)))
                    .on_disabled_hover_text("Nichts ausgewählt")
                    .clicked();
                do_search = ui
                    .add_enabled(!busy, egui::Button::new("Nach Updates suchen").min_size(egui::vec2(0.0, 26.0)))
                    .on_hover_text("Taste F5")
                    .clicked()
                    || do_search;
            });

            // Hinweise – nur, wenn sie gerade etwas bedeuten
            if g.reboot_pending {
                banner(ui, "Ein Neustart ist nötig, um Updates abzuschließen.", |ui| {
                    do_reboot = ui.add_enabled(!busy, egui::Button::new("In 1 Minute neu starten")).clicked();
                });
            }
            if !admin && needs_admin_count > 0 {
                let text = format!("{needs_admin_count} Update(s) brauchen Administratorrechte (Windows/Chocolatey).");
                banner(ui, &text, |ui| {
                    do_elevate = ui.add_enabled(!busy, egui::Button::new("Als Administrator neu starten")).clicked();
                });
            }
            ui.add_space(6.0);
        });

        // ---------- Verlauf ----------
        egui::TopBottomPanel::bottom("log")
            .resizable(true)
            .default_height(120.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Verlauf").strong());
                    if ui.small_button("Logdatei öffnen").clicked() {
                        open_path(&store::log_path());
                    }
                });
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &g.log {
                            let text = RichText::new(line).monospace().size(12.0);
                            let text = if line.contains("FEHLER") || line.contains("Fehler") {
                                text.color(ui.visuals().error_fg_color)
                            } else {
                                text
                            };
                            ui.label(text);
                        }
                    });
            });

        // ---------- Inhalt ----------
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // ----- Programme -----
                let active: usize = g.apps.iter().filter(|r| !r.excluded).count();
                egui::CollapsingHeader::new(RichText::new(format!("Programme ({active})")).strong())
                    .id_salt("programme")
                    .default_open(true)
                    .show(ui, |ui| {
                        if g.searching_apps {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(12.0));
                                ui.label(RichText::new("Suche läuft …").weak());
                            });
                        } else if !g.searched && g.apps.is_empty() {
                            ui.label(RichText::new("Noch nicht gesucht.").weak());
                        } else if active == 0 {
                            ui.label(RichText::new("✓ Alle Programme sind aktuell.").color(GREEN));
                        }

                        if active > 0 {
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!busy, |ui| {
                                    if ui.small_button("Alle auswählen").clicked() {
                                        for r in g.apps.iter_mut() {
                                            r.selected = r.pending() && r.allowed(admin);
                                        }
                                    }
                                    if ui.small_button("Keine").clicked() {
                                        for r in g.apps.iter_mut() {
                                            r.selected = false;
                                        }
                                    }
                                });
                                if g.choco {
                                    ui.label(RichText::new("· Chocolatey erkannt").weak().small());
                                }
                            });
                            ui.add_space(2.0);
                            egui::Grid::new("apps")
                                .striped(true)
                                .num_columns(5)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for row in g.apps.iter_mut().filter(|r| !r.excluded) {
                                        draw_row(ui, row, admin, busy, &mut acts);
                                    }
                                });
                        }

                        // Ausgeschlossene Programme getrennt und eingeklappt
                        let excluded: usize = g.apps.iter().filter(|r| r.excluded).count();
                        if excluded > 0 {
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(
                                RichText::new(format!("Ausgeschlossen ({excluded})")).weak(),
                            )
                            .id_salt("ausgeschlossen")
                            .default_open(false)
                            .show(ui, |ui| {
                                egui::Grid::new("excluded")
                                    .num_columns(5)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        for row in g.apps.iter_mut().filter(|r| r.excluded) {
                                            draw_row(ui, row, admin, busy, &mut acts);
                                        }
                                    });
                            });
                        }
                    });

                ui.add_space(8.0);

                // ----- Windows Update -----
                let n_win = g.win.len();
                egui::CollapsingHeader::new(RichText::new(format!("Windows Update ({n_win})")).strong())
                    .id_salt("windows")
                    .default_open(true)
                    .show(ui, |ui| {
                        if g.searching_win {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(12.0));
                                ui.label(RichText::new("Suche läuft – das kann etwas dauern …").weak());
                            });
                        } else if !g.searched && n_win == 0 {
                            ui.label(RichText::new("Noch nicht gesucht.").weak());
                        } else if n_win == 0 {
                            ui.label(RichText::new("✓ Windows ist aktuell.").color(GREEN));
                        } else {
                            if admin {
                                ui.add_enabled(
                                    !busy,
                                    egui::Checkbox::new(&mut g.win_selected, "Windows-Updates mitinstallieren"),
                                );
                            } else {
                                ui.label(RichText::new("Installation nur als Administrator möglich.").weak());
                            }
                            for u in &g.win {
                                ui.label(format!("•  {}   {}", u.title, u.kb));
                            }
                        }
                    });

                ui.add_space(8.0);

                // ----- Einstellungen -----
                egui::CollapsingHeader::new(RichText::new("Einstellungen").strong())
                    .id_salt("einstellungen")
                    .show(ui, |ui| {
                        if ui
                            .checkbox(&mut self.autostart, "Mit Windows starten (im Infobereich, sucht alle 6 Stunden)")
                            .changed()
                        {
                            let msg = match autostart::set(self.autostart) {
                                Ok(()) if self.autostart => "Autostart aktiviert".to_string(),
                                Ok(()) => "Autostart deaktiviert".to_string(),
                                Err(e) => {
                                    self.autostart = autostart::is_enabled();
                                    format!("Autostart konnte nicht geändert werden: {e:#}")
                                }
                            };
                            g.log(msg);
                        }

                        let mut notifications = !self.cfg.disable_notifications;
                        if ui
                            .checkbox(&mut notifications, "Benachrichtigungen anzeigen (wenn das Fenster geschlossen ist)")
                            .changed()
                        {
                            match Config::modify(|c| c.disable_notifications = !notifications) {
                                Ok(c) => self.cfg = c,
                                Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                            }
                        }

                        ui.add_space(6.0);
                        ui.label(RichText::new("Automatisch installieren (geplanter Task)").strong());
                        ui.horizontal(|ui| {
                            ui.label("Täglich um");
                            ui.add(egui::TextEdit::singleline(&mut self.sched_time).desired_width(50.0));
                            if ui.add_enabled(!busy, egui::Button::new("Einrichten")).clicked() {
                                let msg = match crate::validate_time(&self.sched_time)
                                    .and_then(|_| schedule::create(&self.sched_time, None))
                                {
                                    Ok(()) => format!("Automatische Updates täglich um {} eingerichtet", self.sched_time),
                                    Err(e) => format!("Einrichten fehlgeschlagen: {e:#}"),
                                };
                                g.log(msg);
                            }
                            if ui.add_enabled(!busy, egui::Button::new("Entfernen")).clicked() {
                                let msg = match schedule::remove() {
                                    Ok(()) => "Automatische Updates entfernt".to_string(),
                                    Err(e) => format!("Entfernen fehlgeschlagen: {e:#}"),
                                };
                                g.log(msg);
                            }
                        });
                        ui.label(
                            RichText::new(
                                "Installiert alle nicht ausgeschlossenen Updates, während du angemeldet bist. \
                                 Erfordert Installation nach C:\\Program Files (update-agent setup).",
                            )
                            .weak(),
                        );

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.small_button("Konfigurationsordner öffnen").clicked() {
                                if let Some(dir) = store::config_path().parent() {
                                    open_path(dir);
                                }
                            }
                        });
                    });
            });
        });

        drop(g);

        // ---------- Aktionen ausführen (nach dem Zeichnen, ohne gehaltene Sperre) ----------
        if let Some((id, exclude)) = acts.toggle_exclude {
            self.toggle_exclude(&id, exclude);
        }
        if let Some(up) = acts.load_versions {
            load_versions(&self.s, ctx, up);
        }
        if do_search {
            start_job(&self.s, ctx, admin, search);
        }
        if do_install {
            start_job(&self.s, ctx, admin, install);
        }
        if do_reboot {
            let msg = match ps::schedule_reboot(60) {
                Ok(()) => "Neustart in 1 Minute (abbrechen: shutdown /a)".to_string(),
                Err(e) => format!("Neustart konnte nicht geplant werden: {e:#}"),
            };
            lock(&self.s).log(msg);
        }
        if do_elevate {
            self.relaunch_as_admin();
        }
    }
}

impl App {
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
                let admin = self.admin;
                if let Some(row) = g.apps.iter_mut().find(|r| r.up.id == id) {
                    row.excluded = exclude;
                    row.selected = !exclude && row.state != RowState::Ok && row.allowed(admin);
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
    let allowed = row.allowed(admin);

    ui.add_enabled(
        !busy && row.pending() && allowed,
        egui::Checkbox::without_text(&mut row.selected),
    );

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
                    if row.pending() && allowed {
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
        RowState::Idle if !allowed => {
            ui.label(RichText::new("Admin nötig").color(ORANGE))
                .on_hover_text("Chocolatey-Pakete lassen sich nur mit Administratorrechten aktualisieren.");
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
