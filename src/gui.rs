//! Kleine grafische Oberfläche (egui/eframe). Das Tray-Schnellmenü liegt in `tray.rs`.

use crate::apps::{self, Upgrade};
use crate::store::{self, Config};
use crate::winupdate::{self, WinUpdate};
use crate::{autostart, ps, schedule, sys, tray};
use eframe::egui::{self, Color32, RichText};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub(crate) const TITLE: &str = "Update-Agent";
/// Wie oft im Hintergrund nach Updates gesucht wird.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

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
    /// Verfügbare Versionen (erst nach Klick auf "Version…" geladen).
    pub versions: Option<Vec<String>>,
    pub loading_versions: bool,
}

impl AppRow {
    pub fn target_version(&self) -> &str {
        self.target.as_deref().unwrap_or(&self.up.available)
    }
}

/// Zustand, den UI-Thread, Tray und Hintergrund-Threads teilen.
#[derive(Default)]
pub(crate) struct Shared {
    pub busy: Option<String>,
    pub searched: bool,
    pub apps: Vec<AppRow>,
    pub win: Vec<WinUpdate>,
    pub win_selected: bool,
    pub log: Vec<String>,
    pub reboot_pending: bool,
    pub choco: bool,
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
}

pub(crate) type State = Arc<Mutex<Shared>>;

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
            .with_inner_size([760.0, 620.0])
            .with_min_inner_size([520.0, 420.0]),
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

        // Ohne Fenster-Handle könnten wir das Fenster nicht zurückholen – dann kein Tray.
        if app.hwnd != 0 {
            let env = tray::Env {
                s: app.s.clone(),
                ctx: ctx.clone(),
                admin: app.admin,
                hwnd: app.hwnd,
            };
            if let Err(e) = tray::install(env) {
                app.s.lock().unwrap_or_else(PoisonError::into_inner).log(format!("Tray-Symbol nicht verfügbar: {e:#}"));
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
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
        if g.busy.is_some() {
            return false;
        }
        g.busy = Some("Starte …".into());
    }
    let (s, ctx) = (s.clone(), ctx.clone());
    thread::spawn(move || {
        // Stürzt eine Aufgabe ab, bleibt die Oberfläche bedienbar ("beschäftigt" wird zurückgesetzt).
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&s, &ctx, admin)));
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
        if result.is_err() {
            g.log("Interner Fehler bei der Aufgabe – Details stehen im Log. Bitte erneut versuchen.");
        }
        g.busy = None;
        drop(g);
        ctx.request_repaint();
    });
    true
}

fn set_busy(s: &State, ctx: &egui::Context, msg: &str) {
    s.lock().unwrap_or_else(PoisonError::into_inner).busy = Some(msg.to_string());
    ctx.request_repaint();
}

pub(crate) fn search(s: &State, ctx: &egui::Context, admin: bool) {
    set_busy(s, ctx, "Suche Programm-Updates …");
    // Ist die Konfiguration beschädigt, kennen wir die Ausschlüsse nicht –
    // dann nichts vorauswählen, damit nichts Ausgeschlossenes installiert wird.
    let (cfg, cfg_ok) = match Config::load() {
        Ok(c) => (c, true),
        Err(e) => {
            s.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .log(format!("Konfiguration beschädigt – nichts vorausgewählt: {e:#}"));
            (Config::default(), false)
        }
    };
    let found = apps::find(&cfg);
    {
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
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
        let n = g.apps.len();
        g.log(format!("{n} Programm-Update(s) gefunden"));
    }
    ctx.request_repaint();

    set_busy(s, ctx, "Suche Windows-Updates …");
    let result = winupdate::search();
    let reboot = ps::reboot_pending();
    let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
    match result {
        Ok(ups) => {
            g.log(format!("{} Windows-Update(s) gefunden", ups.len()));
            g.win_selected = !ups.is_empty();
            g.win = ups;
        }
        Err(e) => g.log(format!("Fehler bei Windows Update: {e:#}")),
    }
    g.reboot_pending = reboot;
    g.searched = true;
}

/// Wählt alle installierbaren Programme aus (für "Alle installieren" aus dem Tray).
pub(crate) fn select_all(s: &State, admin: bool, with_windows: bool) {
    let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
    for r in g.apps.iter_mut() {
        r.selected = !r.excluded && r.state != RowState::Ok && (admin || !r.up.source.needs_admin());
    }
    g.win_selected = with_windows && !g.win.is_empty();
}

/// Aktualisiert eine Zeile auf ihre Zielversion und protokolliert das Ergebnis.
/// Nach einem Downgrade wird das Programm ausgeschlossen, damit es nicht sofort wieder hochgezogen wird.
fn upgrade_row(s: &State, ctx: &egui::Context, i: usize, up: &Upgrade, target: Option<String>) {
    let to = target.clone().unwrap_or_else(|| up.available.clone());
    let arrow = apps::arrow(&up.version, &to);
    {
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(row) = g.apps.get_mut(i) {
            row.state = RowState::Running;
        }
        g.busy = Some(format!("{} {} {arrow} {to} …", up.name, up.version));
    }
    ctx.request_repaint();

    let result = match &target {
        Some(v) if *v != up.available => apps::install_version(up, v, true),
        _ => apps::upgrade(up, true),
    };
    let (ok, detail) = match result {
        Ok(ok) => (ok, String::new()),
        Err(e) => (false, format!(" – {e:#}")),
    };

    let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(row) = g.apps.get_mut(i) {
        row.state = if ok { RowState::Ok } else { RowState::Failed };
    }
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
}

/// Lädt im Hintergrund die verfügbaren Versionen einer Zeile.
fn load_versions(s: &State, ctx: &egui::Context, up: Upgrade) {
    let (s, ctx) = (s.clone(), ctx.clone());
    thread::spawn(move || {
        let result = apps::list_versions(&up);
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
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
    let lock = sys::WorkLock::try_acquire();
    if lock.is_none() {
        s.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .log(sys::BUSY_ELSEWHERE);
    }
    lock
}

pub(crate) fn install(s: &State, ctx: &egui::Context, admin: bool) {
    let Some(_lock) = acquire_work_lock(s) else {
        return;
    };
    let todo: Vec<(usize, Upgrade, Option<String>)> = {
        let g = s.lock().unwrap_or_else(PoisonError::into_inner);
        g.apps
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected && r.state != RowState::Ok)
            .filter(|(_, r)| admin || !r.up.source.needs_admin())
            .map(|(i, r)| (i, r.up.clone(), r.target.clone()))
            .collect()
    };
    for (i, up, target) in todo {
        upgrade_row(s, ctx, i, &up, target);
    }

    let (want_windows, has_windows) = {
        let g = s.lock().unwrap_or_else(PoisonError::into_inner);
        (g.win_selected, !g.win.is_empty())
    };
    if want_windows && has_windows && !admin {
        s.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .log("Windows-Updates übersprungen – dafür als Administrator starten.");
    }
    if want_windows && has_windows && admin {
        set_busy(s, ctx, "Windows-Updates werden installiert (kann lange dauern) …");
        let result = winupdate::install_all();
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(sum) => {
                for r in &sum.results {
                    g.log(format!("Windows [{}] {}", winupdate::code_text(r.code), r.title));
                }
                if sum.results.iter().all(|r| r.code == 2) {
                    g.win.clear();
                }
            }
            Err(e) => g.log(format!("Fehler bei Windows Update: {e:#}")),
        }
    }

    let reboot = ps::reboot_pending();
    let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
    g.reboot_pending = reboot;
    g.log("Fertig.");
}

/// Ein einzelnes Programm aktualisieren (aus dem Tray-Untermenü).
pub(crate) fn install_one(s: &State, ctx: &egui::Context, admin: bool, id: &str) {
    let Some(_lock) = acquire_work_lock(s) else {
        return;
    };
    let found = {
        let g = s.lock().unwrap_or_else(PoisonError::into_inner);
        g.apps
            .iter()
            .position(|r| r.up.id == id)
            .map(|i| (i, g.apps[i].up.clone(), g.apps[i].target.clone()))
    };
    match found {
        Some((_, up, _)) if up.source.needs_admin() && !admin => s
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .log(format!("{} braucht Administratorrechte.", up.name)),
        Some((i, up, target)) => upgrade_row(s, ctx, i, &up, target),
        None => {}
    }
    let reboot = ps::reboot_pending();
    s.lock().unwrap_or_else(PoisonError::into_inner).reboot_pending = reboot;
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Fenster schließen = in den Tray minimieren.
        if tray::active() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide(self.hwnd);
            if !self.tray_hint_shown {
                self.tray_hint_shown = true;
                self.s
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .log("Läuft im Infobereich (Tray) weiter – Rechtsklick auf das Symbol für das Schnellmenü.");
            }
        }

        let mut do_search = false;
        let mut do_install = false;
        let mut do_elevate = false;
        let mut do_reboot = false;
        let mut do_load_versions: Option<Upgrade> = None;
        let mut cfg_error: Option<String> = None;

        let s = self.s.clone();
        let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
        let busy = g.busy.is_some();

        // ---------- Kopfzeile ----------
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(TITLE);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.admin {
                        ui.label(RichText::new("Administrator").color(Color32::from_rgb(60, 160, 90)));
                    } else {
                        ui.label(RichText::new("Standardbenutzer").weak());
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                do_search = ui.add_enabled(!busy, egui::Button::new("Nach Updates suchen")).clicked();
                let any = g.apps.iter().any(|r| r.selected && r.state != RowState::Ok)
                    || (self.admin && g.win_selected && !g.win.is_empty());
                do_install = ui
                    .add_enabled(!busy && any, egui::Button::new("Ausgewählte installieren"))
                    .clicked();
                if let Some(msg) = &g.busy {
                    ui.add(egui::Spinner::new());
                    ui.label(msg);
                }
            });
            if !self.admin {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Für Windows- und Chocolatey-Updates werden Administratorrechte benötigt.")
                            .color(ui.visuals().warn_fg_color),
                    );
                    do_elevate = ui.add_enabled(!busy, egui::Button::new("Als Administrator neu starten")).clicked();
                });
            }
            if g.reboot_pending {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Ein Neustart ist nötig, um Updates abzuschließen.")
                            .color(ui.visuals().warn_fg_color),
                    );
                    do_reboot = ui.add_enabled(!busy, egui::Button::new("In 1 Minute neu starten")).clicked();
                });
            }
            ui.add_space(6.0);
        });

        // ---------- Log ----------
        egui::TopBottomPanel::bottom("log")
            .resizable(true)
            .default_height(130.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("Verlauf").strong());
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &g.log {
                            ui.label(RichText::new(line).monospace().size(12.0));
                        }
                    });
            });

        // ---------- Inhalt ----------
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // Programme
                let n_apps = g.apps.len();
                egui::CollapsingHeader::new(RichText::new(format!("Programme ({n_apps})")).strong())
                    .default_open(true)
                    .show(ui, |ui| {
                        if g.choco {
                            let hint = if self.admin {
                                "Chocolatey erkannt."
                            } else {
                                "Chocolatey erkannt – Chocolatey-Updates brauchen Administratorrechte."
                            };
                            ui.label(RichText::new(hint).weak());
                        }
                        if !g.searched && n_apps == 0 {
                            ui.label(RichText::new("Noch nicht gesucht.").weak());
                        } else if n_apps == 0 {
                            ui.label("Alle Programme sind aktuell.");
                        }
                        egui::Grid::new("apps").striped(true).num_columns(6).show(ui, |ui| {
                            for row in g.apps.iter_mut() {
                                let allowed = self.admin || !row.up.source.needs_admin();
                                ui.add_enabled(
                                    !busy && !row.excluded && allowed && row.state != RowState::Ok,
                                    egui::Checkbox::without_text(&mut row.selected),
                                );
                                ui.label(RichText::new(row.up.source.label()).small().weak());
                                let name = RichText::new(&row.up.name);
                                ui.label(if row.excluded { name.weak() } else { name })
                                    .on_hover_text(&row.up.id);
                                // Version: installiert  ↑/↓/=  Ziel  [Version…]
                                ui.horizontal(|ui| {
                                    let to = row.target_version().to_string();
                                    ui.label(&row.up.version);
                                    ui.label(arrow_text(&row.up.version, &to));
                                    match &row.versions {
                                        Some(vs) if !vs.is_empty() => {
                                            let mut picked: Option<String> = None;
                                            egui::ComboBox::from_id_salt(("ver", &row.up.id))
                                                .selected_text(&to)
                                                .height(300.0)
                                                .show_ui(ui, |ui| {
                                                    for v in vs {
                                                        let label = format!("{}  {v}", apps::arrow(&row.up.version, v));
                                                        if ui.selectable_label(*v == to, label).clicked() {
                                                            picked = Some(v.clone());
                                                        }
                                                    }
                                                });
                                            if let Some(v) = picked {
                                                row.target = (v != row.up.available).then_some(v);
                                                if !row.excluded && row.state != RowState::Ok {
                                                    row.selected = true;
                                                }
                                            }
                                        }
                                        _ => {
                                            ui.label(&to);
                                            if row.versions.as_ref().is_some_and(Vec::is_empty) {
                                                ui.label(RichText::new("(keine weiteren Versionen)").weak().small());
                                            }
                                            if row.loading_versions {
                                                ui.add(egui::Spinner::new().size(12.0));
                                            } else if row.versions.is_none()
                                                && ui
                                                    .add_enabled(!busy, egui::Button::new("Version…").small())
                                                    .on_hover_text("Andere Version wählen – auch ältere (Downgrade)")
                                                    .clicked()
                                            {
                                                row.loading_versions = true;
                                                do_load_versions = Some(row.up.clone());
                                            }
                                        }
                                    }
                                });
                                match row.state {
                                    RowState::Idle => ui.label(""),
                                    RowState::Running => ui.add(egui::Spinner::new().size(14.0)),
                                    RowState::Ok => ui.label(RichText::new("aktualisiert").color(Color32::from_rgb(60, 160, 90))),
                                    RowState::Failed => ui.label(RichText::new("fehlgeschlagen").color(ui.visuals().error_fg_color)),
                                };
                                let label = if row.excluded { "wieder einschließen" } else { "ausschließen" };
                                if ui.add_enabled(!busy, egui::Button::new(label).small()).clicked() {
                                    // Frisch laden, ändern, atomar speichern. Ist die Datei beschädigt,
                                    // wird sie nicht überschrieben, sondern ein Fehler gemeldet.
                                    let excluding = !row.excluded;
                                    let id = row.up.id.clone();
                                    match Config::modify(|cfg| {
                                        if excluding {
                                            if !cfg.is_excluded(&id) {
                                                cfg.exclude.push(id.clone());
                                            }
                                        } else {
                                            cfg.exclude.retain(|e| !e.eq_ignore_ascii_case(&id));
                                        }
                                    }) {
                                        Ok(cfg) => {
                                            self.cfg = cfg;
                                            row.excluded = excluding;
                                            if excluding {
                                                row.selected = false;
                                            }
                                        }
                                        Err(e) => cfg_error = Some(format!("Ausschluss nicht gespeichert: {e:#}")),
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    });

                ui.add_space(8.0);

                // Windows Update
                let n_win = g.win.len();
                egui::CollapsingHeader::new(RichText::new(format!("Windows Update ({n_win})")).strong())
                    .default_open(true)
                    .show(ui, |ui| {
                        if !g.searched && n_win == 0 {
                            ui.label(RichText::new("Noch nicht gesucht.").weak());
                        } else if n_win == 0 {
                            ui.label("Windows ist aktuell.");
                        } else {
                            let admin = self.admin;
                            ui.add_enabled(
                                !busy && admin,
                                egui::Checkbox::new(&mut g.win_selected, "Windows-Updates mitinstallieren"),
                            );
                            for u in &g.win {
                                ui.label(format!("•  {}   {}", u.title, u.kb));
                            }
                        }
                    });

                ui.add_space(8.0);

                // Automatik
                egui::CollapsingHeader::new(RichText::new("Automatik").strong()).show(ui, |ui| {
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
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Updates automatisch installieren, täglich um");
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
                        RichText::new("Installiert alle nicht ausgeschlossenen Updates, während du angemeldet bist.")
                            .weak(),
                    );
                });
            });
        });

        drop(g);

        if let Some(msg) = cfg_error {
            self.s.lock().unwrap_or_else(PoisonError::into_inner).log(msg);
        }
        if let Some(up) = do_load_versions {
            load_versions(&self.s, ctx, up);
        }
        if do_search {
            start_job(&self.s, ctx, self.admin, search);
        }
        if do_install {
            start_job(&self.s, ctx, self.admin, install);
        }
        if do_reboot {
            let msg = match ps::schedule_reboot(60) {
                Ok(()) => "Neustart in 1 Minute (abbrechen: shutdown /a)".to_string(),
                Err(e) => format!("Neustart konnte nicht geplant werden: {e:#}"),
            };
            self.s.lock().unwrap_or_else(PoisonError::into_inner).log(msg);
        }
        if do_elevate {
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
                    self.s.lock().unwrap_or_else(PoisonError::into_inner).log("Neustart als Administrator abgebrochen");
                }
            }
        }
    }
}

/// Farbiger Pfeil: ↑ grün (Update), ↓ orange (Downgrade), = grau (gleiche Version).
fn arrow_text(from: &str, to: &str) -> RichText {
    let a = apps::arrow(from, to);
    let color = match a {
        "↑" => Color32::from_rgb(60, 160, 90),
        "↓" => Color32::from_rgb(230, 140, 20),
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
