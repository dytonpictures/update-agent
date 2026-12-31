//! Fensteraufbau: Navigationsbaum links, Seiten rechts.
use crate::win::engine::{self, Scope};

#[path = "werkzeuge.rs"]
mod werkzeuge;
use super::{
    banner, draw_header, draw_row, install, load_versions, lock, open_path, spinner, start_job, win, App, InstallForm,
    Page, RowActions, Shared, GREEN, ORANGE, TITLE,
};
use crate::win::agent::installer;
use crate::win::agent::schedule;
use crate::win::daten::store::{self, Config};
use crate::win::fenster::tray;
use crate::win::system::autostart;
use crate::win::system::ps;
use crate::win::system::sys;
use eframe::egui::{self, Color32, RichText};

/// Wochentage für den geplanten Task: (Anzeige, schtasks-Kürzel; None = täglich).
const DAYS: [(&str, Option<&str>); 8] = [
    ("Täglich", None),
    ("Montags", Some("MON")),
    ("Dienstags", Some("TUE")),
    ("Mittwochs", Some("WED")),
    ("Donnerstags", Some("THU")),
    ("Freitags", Some("FRI")),
    ("Samstags", Some("SAT")),
    ("Sonntags", Some("SUN")),
];

/// Was auf einer Seite angeklickt wurde und nach dem Zeichnen ausgeführt wird.
#[derive(Default)]
struct Actions {
    scope: Scope,
    ota: bool,
    abbrechen: bool,
    schutz: bool,
    inventory: bool,
    diagnose: bool,
    versions: Option<(String, bool)>,
    ziel: Option<(crate::win::quellen::apps::Upgrade, String)>,
    rollback: bool,
    purge: bool,

    search: bool,
    install: bool,
    elevate: bool,
    reboot: bool,
    row: RowActions,
    /// Installieren mit diesen Optionen
    install_self: Option<installer::Options>,
    uninstall: bool,
    /// Neue Agent-Version laden und installieren
    update_agent: bool,
    /// Geplanten Task einrichten/ändern oder entfernen
    schedule: Option<ScheduleChange>,
    /// Gewünschter Update-Kanal
    channel: Option<crate::kern::kanal::Kanal>,
}

enum ScheduleChange {
    Set { time: String, day: Option<&'static str> },
    Remove,
}

impl ScheduleChange {
    /// Argumente für den Admin-Teil (`update-agent schedule …`).
    fn args(&self) -> Vec<String> {
        match self {
            ScheduleChange::Set { time, day } => {
                let mut a = vec!["schedule".to_string(), "--time".into(), time.clone()];
                if let Some(d) = day {
                    a.push("--day".into());
                    a.push((*d).into());
                }
                a
            }
            ScheduleChange::Remove => vec!["schedule".into(), "--remove".into()],
        }
    }

    fn run_here(&self) -> anyhow::Result<()> {
        match self {
            ScheduleChange::Set { time, day } => schedule::create(time, *day),
            ScheduleChange::Remove => schedule::remove(),
        }
    }

    fn done_text(&self) -> String {
        match self {
            ScheduleChange::Set { time, day } => format!(
                "Automatische Updates eingerichtet ({} um {time})",
                DAYS.iter().find(|(_, d)| d == day).map_or("täglich", |(n, _)| n)
            ),
            ScheduleChange::Remove => "Automatische Updates entfernt".into(),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // eframe zeigt das Fenster nach dem ersten Zeichnen unabhängig von with_visible.
        if std::mem::take(&mut self.tray_start) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(!tray::active()));
        }
        crate::win::agent::debug::frame();
        if crate::win::agent::debug::ON {
            let summary = lock(&self.s).debug_summary();
            crate::win::agent::debug::window(ctx, &summary);
        }
        // Fenster schließen = in den Tray minimieren.
        if tray::active() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide(self.hwnd);
            if !self.tray_hint_shown {
                self.tray_hint_shown = true;
                lock(&self.s)
                    .log("Läuft im Infobereich (Tray) weiter – Rechtsklick auf das Symbol für das Schnellmenü.");
            }
        }

        let mut acts = Actions::default();
        let s = self.s.clone();
        let mut g = lock(&s);
        let busy = g.busy.is_some();

        // Nach Installation: installierte Version starten, diese Kopie beenden.
        if g.relaunch_installed {
            // Nur einmal versuchen – sonst bei jedem Neuzeichnen erneut (Log-Flut).
            g.relaunch_installed = false;
            let welcome = std::mem::take(&mut g.relaunch_welcome);
            drop(g);
            win::release_instance();
            tray::remove();
            if let Err(e) = installer::launch_installed() {
                lock(&self.s).log(format!(
                    "{e:#} – bitte dieses Fenster schließen und „Update-Agent“ über das Startmenü öffnen."
                ));
                return;
            }
            if welcome {
                installer::welcome_toast();
            }
            std::process::exit(0);
        }
        // Nach Deinstallation: beenden.
        if g.exit_requested {
            drop(g);
            tray::remove();
            std::process::exit(0);
        }

        // F5 = suchen (von überall)
        if !busy && ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            acts.search = true;
        }

        if !self.page.kompakt(ctx, g.pending_total(), g.kanal) {
            self.navigation(ctx, &g);
        }

        if self.page == Page::Schedule && !self.plan_offen {
            self.refresh_schedule_status(ctx);
        }
        self.plan_offen = self.page == Page::Schedule;
        if self.page == Page::Updates && ctx.screen_rect().height() >= 560.0 {
            // Kompakter Verlauf unter der Update-Liste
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
                self.verlauf.anzeigen(ui, &store::log_path(), &g.log);
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Anzeige der Sitzung leeren").clicked() {
                        g.log.clear();
                    }
                    if ui.small_button("Logdatei öffnen").clicked() {
                        open_path(&store::log_path());
                    }
                });
            }
            Page::Dashboard => {
                egui::ScrollArea::vertical().id_salt(self.page).show(ui, |ui| {
                    let u = crate::kern::ansicht::Uebersicht {
                        kanal: g.kanal,
                        zuletzt: g.last_search.as_deref(),
                        aufgabe: g.busy.as_deref(),
                        offen: g.pending_total(),
                        unvollstaendig: g.suchfehler || g.agent_update_note.is_some(),
                        regeln: &self.cfg.suche,
                    };
                    let n = g.apps.iter().filter(|r| r.selected && r.pending()).count() + g.win_choice().count(&g.win);
                    acts.search |= u.dashboard(
                        ui,
                        &mut self.page,
                        n,
                        g.reboot_pending,
                        g.agent_update.as_ref().map(|r| r.version.as_str()),
                    );
                    if let Some(note) = &g.problem {
                        ui.colored_label(ORANGE, note);
                        if ui.button("Details zu Updates").clicked() {
                            self.page = Page::Updates;
                        }
                    }
                });
            }
            Page::System | Page::Packages | Page::Queue | Page::Agent => {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.werkzeuge(ui, &mut g, busy, &mut acts));
            }

            Page::General => {
                crate::kern::ansicht::design(ui);
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.page_general(ui, &mut g, busy, &mut acts));
            }
            Page::Schedule => {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.page_schedule(ui, &mut g, busy, &mut acts));
            }
            Page::Exclusions => self.page_exclusions(ui, busy, &mut acts),
            Page::About => {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| self.page_about(ui, &mut g, busy, &mut acts));
            }
        });

        self.install_dialog(ctx, busy, &mut acts);
        self.uninstall_dialog(ctx, busy, &mut acts);
        self.report_dialog(ctx, &mut g);

        drop(g);
        self.run_actions(ctx, acts);
    }
}

impl App {
    // ------------------------------------------------------------------
    // Installieren / Deinstallieren
    // ------------------------------------------------------------------

    fn report_dialog(&mut self, ctx: &egui::Context, g: &mut Shared) {
        use crate::win::agent::report;
        use std::sync::mpsc;
        if let Some(rx) = &self.versand {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.versand = None;
                    self.report_text = None;
                    self.versand_fehler = None;
                    report::clear_problem();
                    g.problem = None;
                    g.log("Fehlerbericht privat übermittelt.");
                }
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    self.versand = None;
                    self.versand_fehler = Some(match result {
                        Ok(Err(e)) => format!("Fehler beim Senden. {e}"),
                        _ => "Versand unterbrochen.".into(),
                    });
                }
            }
        }
        let Some(text) = &mut self.report_text else { return };
        if let Some(rx) = &self.ziel_abfrage {
            match rx.try_recv() {
                Ok(Ok(ziel)) => {
                    self.berichtsziel = Some(ziel);
                    self.ziel_abfrage = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    self.ziel_abfrage = None;
                    self.versand_fehler =
                        Some("Keine gültige Freigabe gefunden. Es wurde kein Bericht gesendet.".into());
                }
            }
        }
        let privat = self.berichtsziel.is_some();
        let laeuft = self.versand.is_some();
        let (mut close, mut send) = (false, false);
        egui::Window::new("Fehler melden")
            .collapsible(false).resizable(true).default_width(620.0)
            .max_width((ctx.screen_rect().width()-36.).max(200.))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label("Prüfe den Text und entferne persönliche Angaben und Zugangsdaten.");
                if privat {
                    ui.label("Nur dieser Text wird an das Projektteam über Supabase gesendet. Ab drei Kennungen in 30 Tagen können Fehlercode, Quelle und Anzahl öffentlich auf GitHub erscheinen.");
                } else {
                    ui.label("Du kannst bei GitHub prüfen, ob der private Versand freigeschaltet ist. Dabei bleibt dein Bericht auf diesem PC.");
                    if self.ziel_abfrage.is_some() {
                        ui.label("Freigabe wird geprüft …");
                    } else if ui.button("Privaten Versand prüfen").clicked() {
                        let (tx,rx) = mpsc::channel();
                        self.ziel_abfrage = Some(rx);
                        self.versand_fehler = None;
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(report::nachladen());
                            ctx.request_repaint();
                        });
                    }
                    ui.weak("Ein GitHub-Entwurf überträgt den Text an GitHub. Erst dort veröffentlichen.");
                }
                egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()*0.43).min(360.)).show(ui, |ui| {
                    ui.add_enabled(!laeuft, egui::TextEdit::multiline(text)
                        .code_editor().desired_width(f32::INFINITY).desired_rows(16));
                });
                let problem = privat.then(|| report::pruefen(text).err()).flatten();
                if let Some(e) = &problem { ui.colored_label(ORANGE,e.to_string()); }
                if let Some(e) = &self.versand_fehler { ui.colored_label(ORANGE,e); }
                ui.horizontal_wrapped(|ui| {
                    let titel = if laeuft { "Wird gesendet …" } else if privat { "Privat senden" } else { "GitHub-Entwurf öffnen" };
                    send = ui.add_enabled(!laeuft && self.ziel_abfrage.is_none() && problem.is_none(), egui::Button::new(titel)).clicked();
                    close = ui.add_enabled(!laeuft, egui::Button::new("Abbrechen")).clicked();
                });
            });
        if let (true, Some(ziel)) = (send, self.berichtsziel.clone()) {
            self.versand_fehler = None;
            let (tx, rx) = mpsc::channel();
            self.versand = Some(rx);
            let ctx = ctx.clone();
            let bericht = text.clone();
            std::thread::spawn(move || {
                let _ = tx.send(report::senden(ziel, bericht));
                ctx.request_repaint();
            });
        } else if send {
            match report::open_in_browser(text) {
                Ok(()) => {
                    report::clear_problem();
                    g.problem = None;
                    g.log("Fehlerbericht im Browser geöffnet.");
                    close = true;
                }
                Err(e) => self.versand_fehler = Some(e.to_string()),
            }
        }
        if close {
            self.ziel_abfrage = None;
            self.report_text = None;
            self.versand_fehler = None;
        }
    }

    fn install_dialog(&mut self, ctx: &egui::Context, busy: bool, acts: &mut Actions) {
        let Some(form) = &mut self.install_form else {
            return;
        };
        let mut close = false;
        let replacing = self.installed.clone();
        let title = if replacing.is_some() {
            "Installierte Version ersetzen"
        } else {
            "Auf diesem PC installieren"
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Ziel: {}", sys::installed_exe().display()));
                if let Some(v) = &replacing {
                    ui.label(
                        RichText::new(format!(
                            "Installiert ist Version {v}; diese Datei ist Version {}.",
                            installer::VERSION
                        ))
                        .weak(),
                    );
                }
                ui.add_space(6.0);
                ui.checkbox(&mut form.autostart, "Mit Windows starten (im Infobereich)");
                ui.checkbox(&mut form.start_menu, "Verknüpfung im Startmenü");
                ui.checkbox(&mut form.desktop, "Verknüpfung auf dem Desktop");
                ui.checkbox(&mut form.schedule, "Updates automatisch installieren");
                ui.add_enabled_ui(form.schedule, |ui| {
                    ui.indent("install_sched", |ui| {
                        ui.horizontal(|ui| {
                            let current = DAYS.iter().find(|(_, d)| *d == form.day).map_or("Täglich", |(n, _)| n);
                            egui::ComboBox::from_id_salt("install_day")
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for (name, day) in DAYS {
                                        ui.selectable_value(&mut form.day, day, name);
                                    }
                                });
                            ui.label("um");
                            ui.add(egui::TextEdit::singleline(&mut form.time).desired_width(50.0));
                            ui.label("Uhr");
                        });
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Dafür fragt Windows nach Administratorrechten. Danach startet die installierte Version.",
                    )
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let valid = !form.schedule || schedule::validate_times(&form.time).is_ok();
                    let go = egui::Button::new(RichText::new("Installieren").strong().color(Color32::WHITE))
                        .fill(Color32::from_rgb(30, 136, 229));
                    if ui
                        .add_enabled(!busy && valid, go)
                        .on_disabled_hover_text("Uhrzeit im Format HH:MM")
                        .clicked()
                    {
                        acts.install_self = Some(installer::Options {
                            autostart: form.autostart,
                            start_menu: form.start_menu,
                            desktop: form.desktop,
                            schedule: form.schedule.then(|| (form.time.clone(), form.day.map(str::to_string))),
                            // Eine heruntergeladene Kopie ersetzt die installierte – deren Instanzen sollen enden.
                            keep_pid: None,
                            // Autostart setzt dieses Fenster selbst (als der eigentliche Benutzer).
                            skip_user: true,
                            stop_running: true,
                        });
                        close = true;
                    }
                    if ui.button("Abbrechen").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.install_form = None;
        }
    }

    fn uninstall_dialog(&mut self, ctx: &egui::Context, busy: bool, acts: &mut Actions) {
        if !self.confirm_uninstall {
            return;
        }
        egui::Window::new("Update-Agent deinstallieren?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Entfernt Programm, Startmenü-Eintrag, Autostart und automatische Updates.");
                ui.checkbox(&mut self.purge, "Meine Einstellungen und Protokolle dauerhaft löschen");
                if self.purge {
                    ui.colored_label(ORANGE, "Auch die alten Profildateien werden gelöscht.");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new("Deinstallieren")).clicked() {
                        acts.uninstall = true;
                        acts.purge = self.purge;
                        self.confirm_uninstall = false;
                    }
                    if ui.button("Abbrechen").clicked() {
                        self.confirm_uninstall = false;
                    }
                });
            });
    }
}

impl App {
    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    fn navigation(&mut self, ctx: &egui::Context, g: &Shared) {
        let pending = g.pending_total();
        let excluded = self.cfg.exclude.len();
        // Menü einklappbar (☰) – der Zustand bleibt über Programmstarts erhalten.
        let nav_id = egui::Id::new("nav_collapsed");
        let collapsed = ctx.data_mut(|d| *d.get_persisted_mut_or_default::<bool>(nav_id));
        if collapsed {
            egui::SidePanel::left("nav_small")
                .resizable(false)
                .exact_width(40.0)
                .show(ctx, |ui| {
                    ui.add_space(8.0);
                    if burger(ui).on_hover_text("Menü einblenden").clicked() {
                        ctx.data_mut(|d| d.insert_persisted(nav_id, false));
                    }
                    ui.add_space(8.0);
                    if g.busy.is_some() {
                        spinner(ui, 16.0);
                    } else if pending > 0 {
                        ui.label(RichText::new(pending.to_string()).strong())
                            .on_hover_text(crate::kern::text::count(pending, "Update"));
                    }
                    if g.reboot_pending {
                        ui.label(RichText::new("⚠").color(ORANGE))
                            .on_hover_text("Neustart nötig");
                    }
                });
            return;
        }
        egui::SidePanel::left("nav")
            .resizable(false)
            .exact_width(200.0)
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if burger(ui).on_hover_text("Menü einklappen").clicked() {
                        ctx.data_mut(|d| d.insert_persisted(nav_id, true));
                    }
                    ui.heading(TITLE);
                });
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
                        self.nav_item(ui, Page::Packages, "Programme");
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
                    if self.admin {
                        ui.label(RichText::new("● Administrator").color(GREEN));
                    } else {
                        ui.label(RichText::new("Standardbenutzer").weak());
                    }
                    if g.reboot_pending {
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
        // Volle Breite, Text linksbündig (wie in einem Baum/Explorer).
        let clicked = ui
            .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                ui.add(egui::Button::selectable(selected, text))
            })
            .inner
            .clicked();
        if clicked {
            self.page = page;
            ui.ctx().request_repaint(); // neue Seite sofort zeichnen
        }
    }

    // ------------------------------------------------------------------
    // Seite: Updates
    // ------------------------------------------------------------------

    fn page_updates(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        let admin = self.admin;
        let pending_total = g.pending_total();
        let selected_count = g.apps.iter().filter(|r| r.selected && r.pending()).count() + g.win_choice().count(&g.win);
        // Braucht die Auswahl eine UAC-Abfrage? (Chocolatey/Windows ohne Adminrechte)
        let needs_uac = !admin
            && (g
                .apps
                .iter()
                .any(|r| r.selected && r.pending() && r.needs_elevation(admin))
                || !g.win_choice().is_empty());

        // Statuszeile
        crate::kern::ansicht::Uebersicht {
            kanal: g.kanal,
            offen: pending_total,
            zuletzt: g.last_search.as_deref(),
            aufgabe: g.busy.as_deref(),
            unvollstaendig: g.suchfehler || g.agent_update_note.is_some(),
            regeln: &self.cfg.suche,
        }
        .anzeigen(ui, |ui| {
            spinner(ui, 16.0);
        });
        // Erkannter Fehler: anbieten, ihn zu melden (#14). Gesendet wird nichts ohne Klick.
        if let Some(p) = g.problem.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("Es ist ein Fehler passiert: {p}")).color(ORANGE));
                if ui.small_button("Fehler melden …").clicked() && self.report_text.is_none() {
                    self.report_text = Some(crate::win::agent::report::collect(g.failure_lines()));
                }
                if ui.small_button("Nicht melden").clicked() {
                    crate::win::agent::report::clear_problem();
                    g.problem = None;
                }
            });
        }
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
        ui.horizontal_wrapped(|ui| {
            let label = if selected_count > 0 {
                format!("{} installieren", crate::kern::text::count(selected_count, "Update"))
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
            let response = ui
                .add_enabled(enabled, button.min_size(egui::vec2(170.0, 26.0)))
                .on_disabled_hover_text("Nichts ausgewählt");
            let response = if needs_uac {
                response.on_hover_text(
                    "Für Chocolatey- und Windows-Updates fragt Windows einmal nach Administratorrechten.",
                )
            } else {
                response
            };
            acts.install = response.clicked();
            acts.search |= ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Nach Updates suchen").min_size(egui::vec2(0.0, 26.0)),
                )
                .on_hover_text("Taste F5")
                .clicked();
            ui.add_enabled_ui(!busy, |ui| {
                ui.menu_button("Nur …", |ui| {
                    for scope in [
                        Scope {
                            apps: true,
                            windows: false,
                        },
                        Scope {
                            windows: true,
                            apps: false,
                        },
                    ] {
                        if ui.button(scope.titel()).clicked() {
                            acts.scope = scope;
                            acts.search = true;
                            ui.close();
                        }
                    }
                });
            });
        });

        // Hinweise – nur, wenn sie gerade etwas bedeuten
        if g.reboot_pending {
            banner(ui, "Ein Neustart ist nötig, um Updates abzuschließen.", |ui| {
                acts.reboot = ui
                    .add_enabled(!busy, egui::Button::new("In 1 Minute neu starten"))
                    .clicked();
            });
        }
        if let Some(r) = &g.agent_update {
            let text = if g.agent_auto {
                format!(
                    "Update-Agent {} wird bei den nächsten automatischen Updates installiert.",
                    r.version
                )
            } else {
                format!(
                    "Update-Agent {} ist bereit (installiert: {}).",
                    r.version,
                    installer::VERSION
                )
            };
            banner(ui, &text, |ui| {
                acts.update_agent = ui
                    .add_enabled(!busy, egui::Button::new("Jetzt installieren"))
                    .on_hover_text(
                        "Lädt die neue Version, prüft sie und installiert sie. Windows fragt dabei nach Administratorrechten.",
                    )
                    .clicked();
            });
        }
        if let Some(prev) = g.updated_from.clone() {
            let mut text = format!("Update-Agent wurde von {prev} auf {} aktualisiert.", installer::VERSION);
            if g.kanal.vorabversionen() {
                text.push_str(" Dein Kanal schließt Vorabversionen ein.");
            }
            let (mut info, mut ok) = (false, false);
            banner(ui, &text, |ui| {
                if g.release_notes.is_some() {
                    info = ui.button("Was ist neu?").clicked();
                }
                ok = ui.button("OK").clicked();
            });
            if info {
                self.page = Page::About;
            }
            if ok {
                g.updated_from = None;
            }
        }
        if needs_uac && !busy {
            ui.label(
                RichText::new(
                    "Für einen Teil der Auswahl fragt Windows beim Installieren einmal nach Administratorrechten.",
                )
                .weak()
                .small(),
            );
        }
        if !self.running_installed {
            let text = match &self.installed {
                None => "Nicht installiert – läuft als einzelne Datei.".to_string(),
                Some(v) => format!(
                    "Installiert ist Version {v}, diese Datei ist Version {}.",
                    installer::VERSION
                ),
            };
            let label = if self.installed.is_some() {
                "Installierte Version ersetzen …"
            } else {
                "Auf diesem PC installieren …"
            };
            let mut open = false;
            banner(ui, &text, |ui| {
                open = ui.add_enabled(!busy, egui::Button::new(label)).clicked();
            });
            if open {
                self.install_form = Some(InstallForm::default());
            }
        }

        ui.add_space(6.0);
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // ----- Programme -----
            let active: usize = g.apps.iter().filter(|r| !r.excluded).count();
            egui::CollapsingHeader::new(RichText::new(format!("Programme ({active})")).strong())
                .id_salt("programme")
                .default_open(true)
                .show(ui, |ui| {
                    if g.searching_apps {
                        ui.horizontal(|ui| {
                            spinner(ui, 12.0);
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
                                        r.selected = r.pending();
                                        r.user_choice = true;
                                    }
                                }
                                if ui.small_button("Keine").clicked() {
                                    for r in g.apps.iter_mut() {
                                        r.selected = false;
                                        r.user_choice = true;
                                    }
                                }
                            });
                            if g.choco {
                                ui.label(RichText::new("· Chocolatey erkannt").weak().small());
                            }
                            if g.office {
                                ui.label(RichText::new("· Office erkannt").weak().small());
                            }
                        });
                        ui.add_space(2.0);
                        egui::Grid::new("apps")
                            .striped(true)
                            .num_columns(6)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                draw_header(ui);
                                for row in g.apps.iter_mut().filter(|r| !r.excluded) {
                                    draw_row(ui, row, admin, busy, &mut acts.row);
                                }
                            });
                    }

                    // Ausgeschlossene Programme getrennt und eingeklappt
                    let excluded: usize = g.apps.iter().filter(|r| r.excluded).count();
                    if excluded > 0 {
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new(RichText::new(format!("Ausgeschlossen ({excluded})")).weak())
                            .id_salt("ausgeschlossen")
                            .default_open(false)
                            .show(ui, |ui| {
                                egui::Grid::new("excluded")
                                    .num_columns(6)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        draw_header(ui);
                                        for row in g.apps.iter_mut().filter(|r| r.excluded) {
                                            draw_row(ui, row, admin, busy, &mut acts.row);
                                        }
                                    });
                            });
                    }
                });

            ui.add_space(8.0);

            // ----- Windows Update -----
            let n_win = g.win.len();
            let n_reg = g.win_regular_count();
            let n_opt = n_win - n_reg;
            let head = if n_opt > 0 {
                format!("Windows Update ({n_reg}) · {n_opt} optional")
            } else {
                format!("Windows Update ({n_reg})")
            };
            egui::CollapsingHeader::new(RichText::new(head).strong())
                .id_salt("windows")
                .default_open(true)
                .show(ui, |ui| {
                    if g.searching_win {
                        ui.horizontal(|ui| {
                            spinner(ui, 12.0);
                            ui.label(RichText::new("Suche läuft – das kann etwas dauern …").weak());
                        });
                    } else if !g.searched && n_win == 0 {
                        ui.label(RichText::new("Noch nicht gesucht.").weak());
                    } else if n_win == 0 {
                        ui.label(RichText::new("✓ Windows ist aktuell.").color(GREEN));
                    } else {
                        if n_reg > 0 {
                            if ui
                                .add_enabled(
                                    !busy,
                                    egui::Checkbox::new(&mut g.win_selected, "Windows-Updates mitinstallieren"),
                                )
                                .changed()
                            {
                                g.win_user_choice = true;
                            }
                        } else {
                            ui.label(RichText::new("✓ Alle wichtigen Updates sind installiert.").color(GREEN));
                        }
                        if !admin {
                            ui.label(
                                RichText::new("Windows fragt beim Installieren nach Administratorrechten.")
                                    .weak()
                                    .small(),
                            );
                        }
                        for u in g.win.iter().filter(|u| !u.optional) {
                            // Lange Namen umbrechen statt rechts abschneiden.
                            ui.add(egui::Label::new(win_line(&u.title, &u.kb)).wrap());
                        }
                        if n_opt > 0 {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("Optionale Updates ({n_opt})")).strong());
                            ui.label(
                                RichText::new(
                                    "Treiber und Vorschau-Updates. Sie werden nur installiert, wenn du sie \
                                     anhakst – nie automatisch.",
                                )
                                .weak()
                                .small(),
                            );
                            let optional: Vec<(String, String)> = g
                                .win
                                .iter()
                                .filter(|u| u.optional)
                                .map(|u| (u.id.clone(), win_line(&u.title, &u.kb)))
                                .collect();
                            for (id, line) in optional {
                                ui.horizontal(|ui| {
                                    let mut on = g.win_optional.contains(&id);
                                    let can_pick = !busy && winupdate_id_ok(&id);
                                    if ui
                                        .add_enabled(can_pick, egui::Checkbox::without_text(&mut on))
                                        .changed()
                                    {
                                        g.win_optional.retain(|x| x != &id);
                                        if on {
                                            g.win_optional.push(id.clone());
                                        }
                                    }
                                    ui.add(egui::Label::new(line).wrap());
                                });
                            }
                        }
                    }
                });
        });
    }

    // ------------------------------------------------------------------
    // Einstellungen: Allgemein
    // ------------------------------------------------------------------

    fn page_general(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        page_title(ui, "Allgemein");

        section(ui, "Start", |ui| {
            if ui
                .checkbox(&mut self.autostart, "Mit Windows starten")
                .on_hover_text("Startet den Agenten bei der Windows-Anmeldung.")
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
            let mut anzeigen = self.cfg.show_on_start;
            if ui.checkbox(&mut anzeigen, "Beim Start das Fenster öffnen").changed() {
                match Config::modify(|c| c.show_on_start = anzeigen) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Startoption nicht gespeichert: {e:#}")),
                }
            }
            hint(
                ui,
                "Standardmäßig erscheint nur das Symbol im Infobereich. Ein Klick öffnet das Fenster.",
            );
        });
        section(ui, "Suchregeln", |ui| {
            let mut regeln = self.cfg.suche;
            if regeln.bearbeiten(ui) {
                match Config::modify(|c| c.suche = regeln) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Suchregeln nicht gespeichert: {e:#}")),
                }
            }
        });

        section(ui, "Benachrichtigungen", |ui| {
            let mut on = !self.cfg.disable_notifications;
            if ui.checkbox(&mut on, "Windows-Benachrichtigungen anzeigen").changed() {
                match Config::modify(|c| c.disable_notifications = !on) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(
                ui,
                "Meldet neue Updates und das Ergebnis von Installationen – nur, wenn das Fenster geschlossen ist.",
            );
            if ui.small_button("Testbenachrichtigung senden").clicked() {
                if let Err(e) = crate::win::system::notify::test() {
                    g.log(format!("Testbenachrichtigung fehlgeschlagen: {e:#}"));
                }
            }
        });

        section(ui, "Sicherheit", |ui| {
            let mut on = !self.cfg.disable_restore_point;
            if ui
                .checkbox(
                    &mut on,
                    "Vor Updates mit Administratorrechten einen Wiederherstellungspunkt anlegen",
                )
                .changed()
            {
                match Config::modify(|c| c.disable_restore_point = !on) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(
                ui,
                "Gilt für Windows-, Chocolatey-Updates und die automatischen Updates. Windows legt höchstens einen \
                 Punkt pro 24 Stunden an; ist der Computerschutz aus, laufen die Updates trotzdem.",
            );
        });

        section(ui, "Update-Agent selbst", |ui| {
            let mut on = !self.cfg.disable_agent_auto_update;
            if ui.checkbox(&mut on, "Update-Agent automatisch aktualisieren").changed() {
                match Config::modify(|c| c.disable_agent_auto_update = !on) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(
                ui,
                "Neue Versionen werden bei den automatischen Updates installiert, ohne Rückfrage. \
                 Es wird nur installiert, was nachweislich vom Hersteller stammt (signiert).",
            );
            acts.channel = g.kanal.auswahl(ui, !busy && self.running_installed);
        });

        section(ui, "Paketquellen", |ui| {
            ui.add_enabled(false, egui::Checkbox::new(&mut true, "winget"));
            let mut choco = !self.cfg.disable_chocolatey;
            let changed = ui
                .add_enabled(!busy, egui::Checkbox::new(&mut choco, "Chocolatey (falls installiert)"))
                .changed();
            if changed {
                match Config::modify(|c| c.disable_chocolatey = !choco) {
                    Ok(c) => {
                        self.cfg = c;
                        g.log(if choco {
                            "Chocolatey aktiviert"
                        } else {
                            "Chocolatey deaktiviert"
                        });
                        acts.search = true; // Liste sofort aktualisieren
                    }
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(ui, "Chocolatey-Updates brauchen Administratorrechte.");

            ui.add_space(4.0);
            let mut office = !self.cfg.disable_office;
            if ui
                .add_enabled(
                    !busy,
                    egui::Checkbox::new(&mut office, "Microsoft 365 / Office (Click-to-Run)"),
                )
                .changed()
            {
                match Config::modify(|c| c.disable_office = !office) {
                    Ok(c) => {
                        self.cfg = c;
                        g.log(if office {
                            "Office-Updates aktiviert"
                        } else {
                            "Office-Updates deaktiviert"
                        });
                        acts.search = true;
                    }
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(
                ui,
                "Nutzt Microsofts eigenes Office-Update. Sind Word, Excel & Co. geöffnet, fragt Office selbst nach.",
            );
        });
    }

    // ------------------------------------------------------------------
    // Einstellungen: Automatisch installieren
    // ------------------------------------------------------------------

    fn page_schedule(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        page_title(ui, "Automatisch installieren");

        let protected = sys::running_installed();
        if let Some(rx) = &self.plan {
            match rx.try_recv() {
                Ok(value) => {
                    self.plan = None;
                    self.plan_vorhanden = value.as_ref().ok().map(Option::is_some);
                    self.plan_text = match value {
                        Ok(Some(p)) => {
                            self.sched_time = p.zeiten.clone();
                            self.sched_day = p.tag;
                            p.to_string()
                        }
                        Ok(None) => {
                            self.sched_time = "03:00".into();
                            self.sched_day = None;
                            "Nicht eingerichtet".into()
                        }
                        Err(e) => format!("Zeitplan nicht lesbar: {e:#}"),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.plan = None;
                    self.plan_text = "Abfrage abgebrochen".into();
                }
                Err(_) => {}
            }
        }
        let status = self.plan_vorhanden == Some(true);
        section(ui, "Aufgabenplanung", |ui| {
            if self.plan.is_some() {
                ui.label("Windows wird abgefragt …");
            } else {
                ui.label(&self.plan_text);
                if ui.add_enabled(!busy, egui::Button::new("Neu einlesen")).clicked() {
                    self.refresh_schedule_status(ui.ctx());
                }
            }
        });
        if !protected {
            let mut open = false;
            banner(
                ui,
                "Aus Sicherheitsgründen nur möglich, wenn der Agent installiert ist (C:\\Program Files\\UpdateAgent). \
                 Beim Installieren lässt sich der Zeitplan direkt mit einrichten.",
                |ui| {
                    open = ui
                        .add_enabled(!busy, egui::Button::new("Auf diesem PC installieren …"))
                        .clicked()
                },
            );
            if open {
                self.install_form = Some(InstallForm {
                    schedule: true,
                    ..Default::default()
                });
            }
            ui.add_space(6.0);
        }

        section(ui, "Bedingungen für automatische Installationen", |ui| {
            let mut r = self.cfg.automation.clone();
            ui.checkbox(&mut r.nur_netz, "Nur im Netzbetrieb");
            ui.checkbox(&mut r.ungetaktet, "Nur bei ungetakteter Verbindung");
            ui.checkbox(&mut r.vollbild_pause, "Bei Vollbild, Präsentation oder Spiel pausieren");
            ui.checkbox(&mut r.laufende, "Erkannte laufende Programme überspringen");
            ui.checkbox(
                &mut r.wiederholen,
                "Fehlgeschlagene Programm-Updates einmal nach erneuter Prüfung versuchen",
            );
            for (name, wert, max) in [
                ("Freier Speicher (GiB)", &mut r.frei_gb, 1024u16),
                ("Inaktivität (Minuten)", &mut r.inaktiv_min, 1440),
                ("Wartezeit für reguläre Windows-Updates (Tage)", &mut r.warte_tage, 90),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(name);
                    ui.add(egui::DragValue::new(wert).range(0..=max));
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Mindestakku (%)");
                ui.add(egui::DragValue::new(&mut r.akku_min).range(0..=100));
            });
            ui.weak("0 deaktiviert die jeweilige Grenze. Windows-Sicherheitsupdates haben keine Wartezeit. Nicht erfüllte Bedingungen werden beim nächsten Termin erneut geprüft.");
            if self.cfg.automation != r {
                match Config::modify(|cfg| cfg.automation = r) {
                    Ok(cfg) => self.cfg = cfg,
                    Err(e) => g.log(format!("Regeln nicht gespeichert: {e:#}")),
                }
            }
        });
        section(ui, "Zeitplan", |ui| {
            ui.add_enabled_ui(protected && !busy && self.plan_vorhanden.is_some(), |ui| {
                ui.weak("Eine oder mehrere Uhrzeiten, z. B. 08:00,18:30");
                ui.horizontal_wrapped(|ui| {
                    let current = DAYS
                        .iter()
                        .find(|(_, d)| *d == self.sched_day)
                        .map_or("Täglich", |(n, _)| n);
                    egui::ComboBox::from_id_salt("sched_day")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (name, day) in DAYS {
                                ui.selectable_value(&mut self.sched_day, day, name);
                            }
                        });
                    ui.label("um");
                    ui.add(egui::TextEdit::singleline(&mut self.sched_time).desired_width(182.0));
                    ui.label("Uhr");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let label = if status { "Ändern" } else { "Einrichten" };
                    // schtasks /RL HIGHEST braucht Adminrechte – ohne sie über eine UAC-Abfrage.
                    if ui.button(label).clicked() {
                        match schedule::validate_times(&self.sched_time) {
                            Ok(()) => {
                                acts.schedule = Some(ScheduleChange::Set {
                                    time: self.sched_time.clone(),
                                    day: self.sched_day,
                                })
                            }
                            Err(e) => g.log(format!("Einrichten fehlgeschlagen: {e:#}")),
                        }
                    }
                    if ui.add_enabled(status, egui::Button::new("Entfernen")).clicked() {
                        acts.schedule = Some(ScheduleChange::Remove);
                    }
                });
            });
            hint(
                ui,
                "Installiert alle nicht ausgeschlossenen Updates mit Administratorrechten, während du angemeldet bist. \
                 Es wird nie automatisch neu gestartet.",
            );
        });
    }

    // ------------------------------------------------------------------
    // Einstellungen: Ausschlüsse
    // ------------------------------------------------------------------

    fn page_exclusions(&mut self, ui: &mut egui::Ui, busy: bool, acts: &mut Actions) {
        ui.collapsing("Einzelne Programmversionen sperren", |ui| {
            let mut liste = self.cfg.automation.versionen.clone();
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.sperre).hint_text("Mozilla.Firefox=140.0"));
                let text = self.sperre.trim();
                let valid = text
                    .split_once('=')
                    .is_some_and(|(id, v)| engine::pruefe_id(id).is_ok() && !v.is_empty() && !v.contains('='));
                if ui
                    .add_enabled(!busy && valid, egui::Button::new("Version sperren"))
                    .clicked()
                    && !liste.iter().any(|v| v.eq_ignore_ascii_case(text))
                {
                    liste.push(text.to_string());
                    self.sperre.clear();
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("versionen")
                .max_height(90.)
                .show(ui, |ui| {
                    liste.retain(|v| {
                        !ui.horizontal(|ui| {
                            ui.label(v);
                            ui.add_enabled(!busy, egui::Button::new("Freigeben")).clicked()
                        })
                        .inner
                    });
                });
            if liste != self.cfg.automation.versionen {
                match Config::modify(|c| c.automation.versionen = liste) {
                    Ok(cfg) => {
                        self.cfg = cfg;
                        acts.search = true;
                    }
                    Err(e) => {
                        ui.label(format!("Nicht gespeichert: {e}"));
                    }
                }
            }
        });
        page_title(ui, "Ausschlüsse");
        hint(
            ui,
            "Diese Programme werden nie automatisch aktualisiert. Hinzufügen geht auch über das „…“-Menü in der Update-Liste.",
        );
        ui.add_space(6.0);

        section(ui, "Ausgeschlossene Programme", |ui| {
            if self.cfg.exclude.is_empty() {
                ui.label(RichText::new("Keine.").weak());
            }
            egui::Grid::new("exclusions")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    for id in &self.cfg.exclude {
                        ui.label(id);
                        if ui.add_enabled(!busy, egui::Button::new("Entfernen").small()).clicked() {
                            acts.row.toggle_exclude = Some((id.clone(), false));
                        }
                        ui.end_row();
                    }
                });
        });

        section(ui, "Hinzufügen", |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.new_exclude)
                        .hint_text("z. B. Mozilla.Firefox oder python")
                        .desired_width(260.0),
                );
                let id = self.new_exclude.trim().to_string();
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let clicked = ui
                    .add_enabled(!busy && !id.is_empty(), egui::Button::new("Hinzufügen"))
                    .clicked();
                if (clicked || enter) && !id.is_empty() && !busy {
                    acts.row.toggle_exclude = Some((id, true));
                    self.new_exclude.clear();
                }
            });
            hint(
                ui,
                "winget-ID (exakt, z. B. Mozilla.Firefox) oder Chocolatey-Paketname.",
            );
        });
    }

    // ------------------------------------------------------------------
    // Einstellungen: Info
    // ------------------------------------------------------------------

    fn page_about(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool, acts: &mut Actions) {
        page_title(ui, "Info");
        let exe = std::env::current_exe().unwrap_or_default();
        let protected = sys::exe_is_protected(&exe);

        egui::Grid::new("about")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Version").weak());
                if g.kanal.vorabversionen() {
                    ui.label(format!("{} ({})", installer::VERSION, g.kanal.anzeige()));
                } else {
                    ui.label(installer::VERSION);
                }
                ui.end_row();

                ui.label(RichText::new("Agent-Update").weak());
                ui.horizontal_wrapped(|ui| {
                    if !self.running_installed {
                        ui.label(RichText::new("nur für die installierte Version").weak());
                    } else if let Some(r) = &g.agent_update {
                        ui.label(RichText::new(format!("Version {} verfügbar", r.version)).color(ORANGE));
                        acts.update_agent = ui
                            .add_enabled(!busy, egui::Button::new("Jetzt aktualisieren").small())
                            .clicked();
                    } else if let Some(note) = &g.agent_update_note {
                        ui.label(RichText::new(note).color(ORANGE));
                    } else if g.searched {
                        ui.label(RichText::new("✓ aktuell").color(GREEN));
                    } else {
                        ui.label(RichText::new("wird bei der nächsten Suche geprüft").weak());
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Installation").weak());
                ui.horizontal(|ui| match (&self.installed, self.running_installed) {
                    (Some(_), true) => {
                        ui.label(RichText::new("✓ installiert").color(GREEN));
                        if ui
                            .add_enabled(!busy, egui::Button::new("Deinstallieren …").small())
                            .clicked()
                        {
                            self.purge = false;
                            self.confirm_uninstall = true;
                        }
                    }
                    (Some(v), false) => {
                        ui.label(
                            RichText::new(format!("Version {v} installiert; diese Datei ist eine andere Kopie"))
                                .color(ORANGE),
                        );
                        if ui.add_enabled(!busy, egui::Button::new("Ersetzen …").small()).clicked() {
                            self.install_form = Some(InstallForm::default());
                        }
                    }
                    (None, _) => {
                        ui.label(RichText::new("nicht installiert").color(ORANGE));
                        if ui
                            .add_enabled(!busy, egui::Button::new("Installieren …").small())
                            .clicked()
                        {
                            self.install_form = Some(InstallForm::default());
                        }
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Rechte").weak());
                ui.horizontal(|ui| {
                    ui.label(if self.admin {
                        "Administrator"
                    } else {
                        "Standardbenutzer"
                    });
                    if !self.admin
                        && ui
                            .add_enabled(!busy, egui::Button::new("Als Administrator neu starten").small())
                            .on_hover_text("Meist nicht nötig – Windows fragt beim Installieren selbst nach.")
                            .clicked()
                    {
                        acts.elevate = true;
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Programm").weak());
                ui.vertical(|ui| {
                    ui.label(exe.display().to_string());
                    if protected {
                        ui.label(RichText::new("✓ geschützter Ort").color(GREEN).small());
                    } else {
                        ui.label(
                            RichText::new("Benutzerordner – für automatische Updates bitte installieren")
                                .color(ORANGE)
                                .small(),
                        );
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Fehler melden").weak());
                ui.vertical(|ui| {
                    if ui.button("Fehlerbericht erstellen …").clicked() && self.report_text.is_none() {
                        self.report_text = Some(crate::win::agent::report::collect(g.failure_lines()));
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Anonyme Kennung: {}", self.report_id))
                                .weak()
                                .small(),
                        )
                        .on_hover_text(
                            "Eine Zufallsnummer. Sie zeigt nur, welche Berichte vom selben PC kommen – \
                             nicht, wer du bist.",
                        );
                        if ui.small_button("Zurücksetzen").clicked() {
                            match crate::win::agent::report::reset_id() {
                                Ok(id) => self.report_id = id,
                                Err(e) => g.log(format!("Kennung konnte nicht erneuert werden: {e:#}")),
                            }
                        }
                    });
                });
                ui.end_row();

                ui.label(RichText::new("Paketquellen").weak());
                let mut sources = vec!["winget"];
                if g.choco {
                    sources.push("Chocolatey");
                }
                if g.office {
                    sources.push("Microsoft 365/Office");
                }
                ui.label(sources.join(", "));
                ui.end_row();

                if sys::running_installed() {
                    ui.label(RichText::new("System").weak());
                    ui.horizontal(|ui| {
                        let dir = sys::install_dir();
                        ui.label("system.json")
                            .on_hover_text(dir.join("system.json").display().to_string());
                        if ui.small_button("Ordner öffnen").clicked() {
                            open_path(&dir);
                        }
                    });
                    ui.end_row();
                }
                ui.label(RichText::new("Konfiguration").weak());
                ui.horizontal(|ui| {
                    ui.label("config.json")
                        .on_hover_text(store::config_path().display().to_string());
                    if ui.small_button("Ordner öffnen").clicked() {
                        if let Some(dir) = store::config_path().parent() {
                            open_path(dir);
                        }
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Log").weak());
                ui.horizontal(|ui| {
                    ui.label("update-agent.log")
                        .on_hover_text(store::log_path().display().to_string());
                    if ui.small_button("Öffnen").clicked() {
                        open_path(&store::log_path());
                    }
                });
                ui.end_row();
            });

        if let Some(notes) = &g.release_notes {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("Was ist neu in Version {}", installer::VERSION)).strong());
            egui::ScrollArea::vertical()
                .id_salt("release_notes")
                .max_height(220.0)
                .show(ui, |ui| {
                    for (heading, line) in notes_lines(notes) {
                        if heading {
                            ui.add_space(6.0);
                            ui.label(RichText::new(line).strong());
                        } else if !line.is_empty() {
                            ui.label(line);
                        }
                    }
                });
        }
    }

    // ------------------------------------------------------------------
    // Aktionen nach dem Zeichnen (ohne gehaltene Sperre)
    // ------------------------------------------------------------------

    fn run_actions(&mut self, ctx: &egui::Context, mut acts: Actions) {
        self.werkzeug_aktionen(ctx, &mut acts);
        let admin = self.admin;
        if let Some((id, exclude)) = acts.row.toggle_exclude {
            self.toggle_exclude(&id, exclude);
        }
        if let Some(up) = acts.row.load_versions {
            load_versions(&self.s, ctx, up);
        }
        if acts.search {
            start_job(&self.s, ctx, admin, move |s, c, _| super::suche(s, c, acts.scope));
        }
        if acts.install {
            let reboot = std::mem::take(&mut self.reboot_danach) && self.page == Page::Queue;
            let delay = self.reboot_min * 60;
            start_job(&self.s, ctx, admin, move |s, c, a| {
                if install(s, c, a) && reboot && lock(s).reboot_pending {
                    let msg = match ps::schedule_reboot(delay) {
                        Ok(()) => format!("Neustart in {} min. Abbrechen unter System.", delay / 60),
                        Err(e) => format!("Neustart fehlgeschlagen: {e}"),
                    };
                    lock(s).log(msg);
                }
            });
        }
        if acts.reboot {
            let minuten = if self.page == Page::System { self.reboot_min } else { 1 };
            let msg = match ps::schedule_reboot(minuten * 60) {
                Ok(()) => format!("Neustart in {minuten} min. Abbrechen unter System."),
                Err(e) => format!("Neustart konnte nicht geplant werden: {e:#}"),
            };
            lock(&self.s).log(msg);
        }
        if acts.elevate {
            self.relaunch_as_admin();
        }
        if let Some(opts) = acts.install_self {
            start_job(&self.s, ctx, admin, move |s, ctx, admin| {
                // Die Neuinstallation beendet andere Agent-Prozesse – nie während eines Update-Laufs.
                let Some(_work) = crate::win::fenster::gui::acquire_work_lock(s) else {
                    return;
                };
                lock(s).busy = Some(crate::kern::text::confirm_uac("wird installiert"));
                ctx.request_repaint();
                let result = if admin {
                    installer::install(&opts).map(|_| 0)
                } else {
                    installer::run_elevated(&opts.to_args())
                };
                // Benutzerbezogenes (Autostart) hier, im Prozess des eigentlichen Benutzers.
                let user = match result {
                    Ok(0) => opts.apply_user_parts().err(),
                    _ => None,
                };
                let mut g = lock(s);
                match result {
                    Ok(0) => {
                        if let Some(e) = user {
                            g.log(format!("Autostart konnte nicht eingerichtet werden: {e:#}"));
                        }
                        g.log(format!(
                            "Installiert nach {} – starte installierte Version …",
                            sys::installed_exe().display()
                        ));
                        g.relaunch_installed = true;
                        g.relaunch_welcome = true;
                    }
                    Ok(code) => g.log(format!(
                        "Installation fehlgeschlagen (Fehlercode {code}) – Details in der Logdatei."
                    )),
                    Err(e) => g.log(format!("Installation abgebrochen: {e:#}")),
                }
                ctx.request_repaint();
            });
        }
        if let Some(change) = acts.schedule {
            let (tx, rx) = std::sync::mpsc::channel();
            let started = start_job(&self.s, ctx, admin, move |s, ctx, admin| {
                lock(s).busy = Some(crate::kern::text::confirm_uac("Zeitplan wird gespeichert"));
                ctx.request_repaint();
                let result = if admin {
                    change.run_here()
                } else {
                    match installer::run_elevated(&change.args()) {
                        Ok(0) => Ok(()),
                        Ok(code) => Err(anyhow::anyhow!("Fehlercode {code} – Details in der Logdatei")),
                        Err(e) => Err(e),
                    }
                };
                let msg = match result {
                    Ok(()) => change.done_text(),
                    Err(e) => format!("Zeitplan nicht geändert: {e:#}"),
                };
                lock(s).log(msg);
                let _ = tx.send(schedule::read());
                ctx.request_repaint();
            });
            if started {
                self.plan = Some(rx);
            }
        }
        if let Some(channel) = acts.channel {
            start_job(&self.s, ctx, admin, move |s, ctx, admin| {
                lock(s).busy = Some(crate::kern::text::confirm_uac("Einstellung wird gespeichert"));
                ctx.request_repaint();
                let result = if admin {
                    crate::win::agent::selfupdate::set_channel(channel)
                } else {
                    let arg = channel.name();
                    match installer::run_elevated(&["channel".to_string(), arg.to_string()]) {
                        Ok(0) => Ok(()),
                        Ok(code) => Err(anyhow::anyhow!("Fehlercode {code} – Details in der Logdatei")),
                        Err(e) => Err(e),
                    }
                };
                let mut g = lock(s);
                // Was wirklich gilt, steht in der Datei im Programmordner.
                let vorher = g.kanal;
                g.kanal = crate::win::agent::selfupdate::channel();
                let geaendert = vorher != g.kanal;
                if geaendert {
                    g.agent_update = None;
                    g.agent_update_note = None;
                    g.agent_auto = false;
                    g.notified_agent_version = None;
                }
                let name = g.kanal.anzeige();
                g.log(match result {
                    Ok(()) => format!("Aktiver Update-Kanal: {name}"),
                    Err(e) => format!("Einstellung nicht geändert: {e:#}"),
                });
                drop(g);
                if geaendert {
                    super::agent_pruefen(s, ctx);
                }
                ctx.request_repaint();
            });
        }
        if acts.update_agent {
            start_job(&self.s, ctx, admin, crate::win::fenster::gui::update_agent);
        }
        if acts.uninstall {
            start_job(&self.s, ctx, admin, move |s, ctx, admin| {
                // Die Deinstallation beendet andere Agent-Prozesse – nie während eines Update-Laufs.
                let Some(_work) = crate::win::fenster::gui::acquire_work_lock(s) else {
                    return;
                };
                lock(s).busy = Some(crate::kern::text::confirm_uac("wird deinstalliert"));
                ctx.request_repaint();
                let me = std::process::id();
                let result = if admin {
                    installer::uninstall(acts.purge, Some(me), true).map(|_| 0)
                } else {
                    // Admin-Teil nur für das Rechnerweite; Benutzerbezogenes danach hier (richtiges Konto).
                    installer::run_elevated(&[
                        "uninstall".into(),
                        "--quiet".into(),
                        "--keep-pid".into(),
                        me.to_string(),
                        "--skip-user".into(),
                    ])
                };
                // Auch nach einem unvollständigen Admin-Teil die eigenen Einträge entfernen – nur bei Abbruch nicht.
                let user_errors = match (&result, admin) {
                    (Ok(_), false) => installer::remove_user_parts(acts.purge),
                    _ => Vec::new(),
                };
                let mut g = lock(s);
                let farewell = match result {
                    Ok(0) if user_errors.is_empty() => {
                        g.log("Deinstalliert.");
                        g.exit_requested = true;
                        true
                    }
                    Ok(code) => {
                        let mut parts = user_errors;
                        if code != 0 {
                            parts.insert(0, format!("Fehlercode {code} (Details in der Logdatei)"));
                        }
                        g.log(format!("Deinstallation unvollständig – {}", parts.join("; ")));
                        false
                    }
                    Err(e) => {
                        g.log(format!("Deinstallation abgebrochen: {e:#}"));
                        false
                    }
                };
                drop(g);
                if farewell {
                    // Ohne eigene App-ID: sonst stünden Registry-Eintrag und Symbol gleich wieder da.
                    crate::win::system::notify::farewell(
                        "Update-Agent deinstalliert",
                        "Konfiguration und Log wurden behalten.",
                    );
                }
                ctx.request_repaint();
            });
        }
    }
}

// ----------------------------------------------------------------------
// Seite: Verlauf
// ----------------------------------------------------------------------

fn log_view(ui: &mut egui::Ui, lines: &[String]) {
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for line in lines {
                let text = RichText::new(line).monospace().size(12.0);
                let text = if line.contains("FEHLER") || line.contains("Fehler") {
                    text.color(ui.visuals().error_fg_color)
                } else {
                    text
                };
                ui.label(text);
            }
        });
}

/// Release-Notizen (Markdown aus CHANGELOG.md) lesbar machen: `### Neu` → Überschrift,
/// `- Punkt` → `• Punkt`, Sternchen und Backticks weg. Gibt (Überschrift?, Text) je Zeile zurück.
fn notes_lines(notes: &str) -> Vec<(bool, String)> {
    notes
        .lines()
        .map(|l| {
            let l = l.trim();
            let clean = |t: &str| t.replace("**", "").replace(['*', '`'], "");
            if let Some(h) = l.strip_prefix("### ").or_else(|| l.strip_prefix("## ")) {
                (true, clean(h))
            } else if let Some(item) = l.strip_prefix("- ") {
                (false, format!("•  {}", clean(item)))
            } else {
                (false, clean(l))
            }
        })
        .collect()
}

/// Knopf mit drei Strichen (☰) – gezeichnet, damit er nicht von einer Schriftart abhängt.
fn burger(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        if response.hovered() {
            ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
        }
        let stroke = egui::Stroke::new(2.0_f32, visuals.fg_stroke.color);
        for dy in [-6.0_f32, 0.0, 6.0] {
            let y = rect.center().y + dy;
            ui.painter().line_segment(
                [egui::pos2(rect.left() + 5.0, y), egui::pos2(rect.right() - 5.0, y)],
                stroke,
            );
        }
    }
    response
}

fn page_title(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.heading(title);
    ui.add_space(6.0);
}

/// Gruppe mit Überschrift.
fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    ui.indent(title, add);
    ui.add_space(8.0);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).weak().small());
}

/// Zeile für ein Windows-Update. Die KB-Nummer nur anhängen, wenn sie nicht schon im Titel steht.
/// Nur Updates mit gültiger ID lassen sich anhaken (ältere Suchergebnisse haben keine).
fn winupdate_id_ok(id: &str) -> bool {
    crate::win::quellen::winupdate::is_update_id(id)
}

fn win_line(title: &str, kb: &str) -> String {
    let kb = kb.trim();
    if kb.is_empty() || title.contains(kb) {
        format!("•  {title}")
    } else {
        format!("•  {title}   {kb}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn release_notes_are_readable() {
        let lines = super::notes_lines("### Neu\n- **Beta:** unter *Info* `system.json`\n\nText");
        assert_eq!(lines[0], (true, "Neu".to_string()));
        assert_eq!(lines[1], (false, "•  Beta: unter Info system.json".to_string()));
        assert_eq!(lines[2], (false, String::new()));
        assert_eq!(lines[3], (false, "Text".to_string()));
    }

    #[test]
    fn win_line_shows_kb_only_once() {
        assert_eq!(
            super::win_line("Defender-Update – KB2267602 (Version 1.4)", "KB2267602"),
            "•  Defender-Update – KB2267602 (Version 1.4)"
        );
        assert_eq!(
            super::win_line("Kumulatives Update", "KB5050"),
            "•  Kumulatives Update   KB5050"
        );
        assert_eq!(super::win_line("Treiber", ""), "•  Treiber");
    }
}
