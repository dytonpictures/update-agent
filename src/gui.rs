//! Kleine grafische Oberfläche (egui/eframe).

use crate::apps::{self, Upgrade};
use crate::store::{self, Config};
use crate::winupdate::{self, WinUpdate};
use crate::{ps, schedule};
use eframe::egui::{self, Color32, RichText};
use std::sync::{Arc, Mutex};
use std::thread;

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

pub struct App {
    s: State,
    cfg: Config,
    admin: bool,
    sched_time: String,
}

/// Startet das Fenster.
pub fn run() -> anyhow::Result<()> {
    detach_console();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Update-Agent")
            .with_inner_size([760.0, 620.0])
            .with_min_inner_size([520.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Update-Agent",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI-Fehler: {e}"))
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let app = Self {
            s: State::default(),
            cfg: Config::load().unwrap_or_default(),
            admin: ps::is_admin(),
            sched_time: "03:00".into(),
        };
        app.spawn(ctx, search); // beim Start direkt suchen
        app
    }

    fn spawn(&self, ctx: &egui::Context, job: fn(&State, &egui::Context, bool)) {
        let (s, ctx, admin) = (self.s.clone(), ctx.clone(), self.admin);
        s.lock().unwrap().busy = Some("Starte …".into());
        thread::spawn(move || {
            job(&s, &ctx, admin);
            s.lock().unwrap().busy = None;
            ctx.request_repaint();
        });
    }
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
                ui.heading("Update-Agent");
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
                        RichText::new("Für Windows-Updates werden Administratorrechte benötigt.")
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
                                ui.label(format!("•  {}   {}  ({:.1} MB)", u.title, u.kb, u.size_mb));
                            }
                        }
                    });

                ui.add_space(8.0);

                // Automatik
                egui::CollapsingHeader::new(RichText::new("Automatische Updates").strong()).show(ui, |ui| {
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
                        RichText::new("Installiert alle nicht ausgeschlossenen Updates, während du angemeldet bist.")
                            .weak(),
                    );
                });
            });
        });

        drop(g);

        if do_search {
            self.spawn(ctx, search);
        }
        if do_install {
            self.spawn(ctx, install);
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
            match ps::run(&script) {
                Ok(_) => std::process::exit(0),
                Err(_) => self.s.lock().unwrap().log("Neustart als Administrator abgebrochen"),
            }
        }
    }
}

/// Bei Doppelklick öffnet Windows ein Konsolenfenster – das schließen wir wieder,
/// aber nur, wenn die Konsole uns allein gehört (nicht, wenn aus einem Terminal gestartet).
fn detach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    unsafe {
        let mut pids = [0u32; 4];
        if GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) == 1 {
            FreeConsole();
        }
    }
}
