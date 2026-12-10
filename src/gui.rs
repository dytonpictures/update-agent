//! Kleine grafische Oberfläche (egui/eframe) mit Tray-Symbol.

use crate::apps::{self, Upgrade};
use crate::store::{self, Config};
use crate::winupdate::{self, WinUpdate};
use crate::{autostart, ps, schedule};
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TITLE: &str = "Update-Agent";
/// Wie oft im Hintergrund nach Updates gesucht wird.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Copy, PartialEq)]
enum RowState {
    Idle,
    Running,
    Ok,
    Failed,
}

struct AppRow {
    up: Upgrade,
    selected: bool,
    state: RowState,
}

/// Zustand, den UI-Thread und Hintergrund-Threads teilen.
#[derive(Default)]
struct Shared {
    busy: Option<String>,
    searched: bool,
    apps: Vec<AppRow>,
    win: Vec<WinUpdate>,
    win_selected: bool,
    log: Vec<String>,
    reboot_pending: bool,
    choco: bool,
}

impl Shared {
    fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        store::log(&msg);
        let ts = chrono::Local::now().format("%H:%M:%S");
        self.log.push(format!("{ts}  {msg}"));
    }
}

type State = Arc<Mutex<Shared>>;
type Job = fn(&State, &egui::Context, bool);

pub struct App {
    s: State,
    cfg: Config,
    admin: bool,
    sched_time: String,
    autostart: bool,
    hwnd: isize,
    tray: Option<TrayIcon>,
    quit: Arc<AtomicBool>,
    tray_hint_shown: bool,
}

/// Startet das Fenster. Mit `start_in_tray` bleibt es zunächst unsichtbar.
pub fn run(start_in_tray: bool) -> anyhow::Result<()> {
    if win::focus_existing_instance() {
        return Ok(());
    }
    win::detach_console();

    let icon = egui::IconData {
        rgba: icon_rgba(32),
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
        let mut app = Self {
            s: State::default(),
            cfg: Config::load().unwrap_or_default(),
            admin: ps::is_admin(),
            sched_time: "03:00".into(),
            autostart: autostart::is_enabled(),
            hwnd: win::hwnd(cc).unwrap_or(0),
            tray: None,
            quit: Arc::new(AtomicBool::new(false)),
            tray_hint_shown: false,
        };

        // Ohne Fenster-Handle könnten wir das Fenster nicht zurückholen – dann kein Tray.
        if app.hwnd != 0 {
            match create_tray(&app, &ctx) {
                Ok(tray) => app.tray = Some(tray),
                Err(e) => app.s.lock().unwrap().log(format!("Tray-Symbol nicht verfügbar: {e:#}")),
            }
        }

        start_job(&app.s, &ctx, app.admin, search); // beim Start direkt suchen

        // Regelmäßige Suche im Hintergrund.
        let (s, ctx2, admin) = (app.s.clone(), ctx.clone(), app.admin);
        thread::spawn(move || loop {
            thread::sleep(CHECK_INTERVAL);
            if s.lock().unwrap().busy.is_none() {
                start_job(&s, &ctx2, admin, search);
            }
        });

        app
    }
}

/// Startet eine Aufgabe in einem Hintergrund-Thread.
fn start_job(s: &State, ctx: &egui::Context, admin: bool, job: Job) {
    let (s, ctx) = (s.clone(), ctx.clone());
    s.lock().unwrap().busy = Some("Starte …".into());
    thread::spawn(move || {
        job(&s, &ctx, admin);
        s.lock().unwrap().busy = None;
        ctx.request_repaint();
    });
}

fn create_tray(app: &App, ctx: &egui::Context) -> anyhow::Result<TrayIcon> {
    let open = MenuItem::new("Öffnen", true, None);
    let check = MenuItem::new("Nach Updates suchen", true, None);
    let exit = MenuItem::new("Beenden", true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &check, &PredefinedMenuItem::separator(), &exit])?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(TITLE)
        .with_icon(tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32)?)
        .build()?;

    let hwnd = app.hwnd;

    // Linksklick auf das Symbol: Fenster anzeigen.
    let ctx_click = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            win::show(hwnd);
            ctx_click.request_repaint();
        }
    }));

    // Menü-Einträge.
    let (open_id, check_id, exit_id) = (open.id().clone(), check.id().clone(), exit.id().clone());
    let (s, ctx, admin, quit) = (app.s.clone(), ctx.clone(), app.admin, app.quit.clone());
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            win::show(hwnd);
        } else if e.id == check_id {
            if s.lock().unwrap().busy.is_none() {
                start_job(&s, &ctx, admin, search);
            }
            win::show(hwnd);
        } else if e.id == exit_id {
            if s.lock().unwrap().busy.is_some() {
                s.lock().unwrap().log("Bitte warten – es läuft noch eine Aufgabe.");
                win::show(hwnd);
            } else {
                quit.store(true, Ordering::SeqCst);
                // Falls das (versteckte) Fenster nicht mehr neu zeichnet: hart beenden.
                thread::spawn(|| {
                    thread::sleep(Duration::from_secs(2));
                    std::process::exit(0);
                });
            }
        }
        ctx.request_repaint();
    }));

    Ok(tray)
}

fn set_busy(s: &State, ctx: &egui::Context, msg: &str) {
    s.lock().unwrap().busy = Some(msg.to_string());
    ctx.request_repaint();
}

fn search(s: &State, ctx: &egui::Context, admin: bool) {
    set_busy(s, ctx, "Suche Programm-Updates …");
    let cfg = Config::load().unwrap_or_default();
    let found = apps::find(&cfg);
    {
        let mut g = s.lock().unwrap();
        for e in &found.errors {
            g.log(format!("Fehler: {e}"));
        }
        g.choco = found.choco_available;
        g.apps = found
            .upgrades
            .into_iter()
            .map(|up| AppRow {
                selected: !cfg.is_excluded(&up.id) && (admin || !up.source.needs_admin()),
                up,
                state: RowState::Idle,
            })
            .collect();
        let n = g.apps.len();
        g.log(format!("{n} Programm-Update(s) gefunden"));
    }
    ctx.request_repaint();

    set_busy(s, ctx, "Suche Windows-Updates (kann etwas dauern) …");
    let result = winupdate::search();
    let reboot = ps::reboot_pending();
    let mut g = s.lock().unwrap();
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

fn install(s: &State, ctx: &egui::Context, admin: bool) {
    let todo: Vec<(usize, Upgrade)> = {
        let g = s.lock().unwrap();
        g.apps
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected && r.state != RowState::Ok)
            .filter(|(_, r)| admin || !r.up.source.needs_admin())
            .map(|(i, r)| (i, r.up.clone()))
            .collect()
    };

    for (i, up) in todo {
        {
            let mut g = s.lock().unwrap();
            g.apps[i].state = RowState::Running;
            g.busy = Some(format!("Aktualisiere {} …", up.name));
        }
        ctx.request_repaint();
        let ok = apps::upgrade(&up, true).unwrap_or(false);
        let mut g = s.lock().unwrap();
        g.apps[i].state = if ok { RowState::Ok } else { RowState::Failed };
        g.log(format!(
            "{} [{}] {}",
            if ok { "OK     " } else { "FEHLER " },
            up.source.label(),
            up.name
        ));
    }

    let do_windows = admin && {
        let g = s.lock().unwrap();
        g.win_selected && !g.win.is_empty()
    };
    if do_windows {
        set_busy(s, ctx, "Windows-Updates werden geladen und installiert (kann lange dauern) …");
        let result = winupdate::install_all();
        let mut g = s.lock().unwrap();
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
    let mut g = s.lock().unwrap();
    g.reboot_pending = reboot;
    g.log("Fertig.");
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // "Beenden" aus dem Tray-Menü.
        if self.quit.load(Ordering::SeqCst) {
            self.tray = None; // Symbol sauber entfernen
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // Fenster schließen = in den Tray minimieren.
        if self.tray.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide(self.hwnd);
            if !self.tray_hint_shown {
                self.tray_hint_shown = true;
                self.s
                    .lock()
                    .unwrap()
                    .log("Läuft im Infobereich (Tray) weiter – Beenden über Rechtsklick auf das Symbol.");
            }
        }

        let mut do_search = false;
        let mut do_install = false;
        let mut do_elevate = false;
        let mut do_reboot = false;

        let s = self.s.clone();
        let mut g = s.lock().unwrap();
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
                                let excluded = self.cfg.is_excluded(&row.up.id);
                                let allowed = self.admin || !row.up.source.needs_admin();
                                ui.add_enabled(
                                    !busy && !excluded && allowed && row.state != RowState::Ok,
                                    egui::Checkbox::without_text(&mut row.selected),
                                );
                                ui.label(RichText::new(row.up.source.label()).small().weak());
                                let name = RichText::new(&row.up.name);
                                ui.label(if excluded { name.weak() } else { name })
                                    .on_hover_text(&row.up.id);
                                ui.label(format!("{}  →  {}", row.up.version, row.up.available));
                                match row.state {
                                    RowState::Idle => ui.label(""),
                                    RowState::Running => ui.add(egui::Spinner::new().size(14.0)),
                                    RowState::Ok => ui.label(RichText::new("aktualisiert").color(Color32::from_rgb(60, 160, 90))),
                                    RowState::Failed => ui.label(RichText::new("fehlgeschlagen").color(ui.visuals().error_fg_color)),
                                };
                                let label = if excluded { "wieder einschließen" } else { "ausschließen" };
                                if ui.add_enabled(!busy, egui::Button::new(label).small()).clicked() {
                                    if excluded {
                                        self.cfg.exclude.retain(|e| !e.eq_ignore_ascii_case(&row.up.id));
                                    } else {
                                        self.cfg.exclude.push(row.up.id.clone());
                                        row.selected = false;
                                    }
                                    let _ = self.cfg.save();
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

        if do_search {
            start_job(&self.s, ctx, self.admin, search);
        }
        if do_install {
            start_job(&self.s, ctx, self.admin, install);
        }
        if do_reboot {
            let _ = ps::run("shutdown /r /t 60 /c 'Update-Agent: Neustart zum Abschliessen von Updates'");
            self.s.lock().unwrap().log("Neustart in 1 Minute (abbrechen: shutdown /a)");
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
                    self.tray = None;
                    std::process::exit(0);
                }
                Err(_) => {
                    win::focus_existing_instance(); // Sperre wieder übernehmen
                    self.s.lock().unwrap().log("Neustart als Administrator abgebrochen");
                }
            }
        }
    }
}

/// Symbol: blauer Kreis mit weißem Pfeil nach unten (RGBA, quadratisch).
fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut v = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // auf ein 32er-Raster normieren
            let fx = (x as f32 + 0.5) / s * 32.0;
            let fy = (y as f32 + 0.5) / s * 32.0;
            let in_circle = ((fx - 16.0).powi(2) + (fy - 16.0).powi(2)).sqrt() <= 15.0;
            let shaft = (fx - 16.0).abs() < 2.5 && fy > 7.0 && fy < 18.0;
            let head = (16.0..=25.0).contains(&fy) && (fx - 16.0).abs() < 25.0 - fy;
            let px = if !in_circle {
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
mod win {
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
