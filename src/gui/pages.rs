//! Fensteraufbau: Navigationsbaum links, Seiten rechts.

use super::{
    banner, draw_row, install, load_versions, lock, open_path, search, start_job, win, App, Page,
    RowActions, Shared, GREEN, ORANGE, SCHED_NO, SCHED_YES, TITLE,
};
use crate::store::{self, Config};
use crate::{autostart, ps, schedule, sys, tray};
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
    search: bool,
    install: bool,
    elevate: bool,
    reboot: bool,
    row: RowActions,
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

        let mut acts = Actions::default();
        let s = self.s.clone();
        let mut g = lock(&s);
        let busy = g.busy.is_some();

        // F5 = suchen (von überall)
        if !busy && ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            acts.search = true;
        }

        self.navigation(ctx, &g);

        if self.page == Page::Updates {
            // Kompakter Verlauf unter der Update-Liste
            egui::TopBottomPanel::bottom("log")
                .resizable(true)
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
            Page::History => page_history(ui, &mut g),
            Page::General => self.page_general(ui, &mut g, busy, &mut acts),
            Page::Schedule => self.page_schedule(ui, &mut g, busy),
            Page::Exclusions => self.page_exclusions(ui, busy, &mut acts),
            Page::About => self.page_about(ui, &g),
        });

        drop(g);
        self.run_actions(ctx, acts);
    }
}

impl App {
    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    fn navigation(&mut self, ctx: &egui::Context, g: &Shared) {
        let pending = g.pending_total();
        let excluded = self.cfg.exclude.len();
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
                        self.nav_item(ui, Page::Updates, &updates);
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
        let text = if selected { RichText::new(label).strong() } else { RichText::new(label) };
        // Volle Breite, Text linksbündig (wie in einem Baum/Explorer).
        let clicked = ui
            .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                ui.add(egui::SelectableLabel::new(selected, text))
            })
            .inner
            .clicked();
        if clicked {
            if page == Page::Schedule {
                self.refresh_schedule_status(ui.ctx()); // beim Öffnen frisch abfragen
            }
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
        let selected_count = g
            .apps
            .iter()
            .filter(|r| r.selected && r.pending() && r.allowed(admin))
            .count()
            + if admin && g.win_selected { g.win.len() } else { 0 };
        let needs_admin_count = g.apps.iter().filter(|r| r.pending() && !r.allowed(admin)).count()
            + if admin { 0 } else { g.win.len() };

        // Statuszeile
        ui.add_space(6.0);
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
            acts.install = ui
                .add_enabled(enabled, button.min_size(egui::vec2(170.0, 26.0)))
                .on_disabled_hover_text("Nichts ausgewählt")
                .clicked();
            acts.search |= ui
                .add_enabled(!busy, egui::Button::new("Nach Updates suchen").min_size(egui::vec2(0.0, 26.0)))
                .on_hover_text("Taste F5")
                .clicked();
        });

        // Hinweise – nur, wenn sie gerade etwas bedeuten
        if g.reboot_pending {
            banner(ui, "Ein Neustart ist nötig, um Updates abzuschließen.", |ui| {
                acts.reboot = ui.add_enabled(!busy, egui::Button::new("In 1 Minute neu starten")).clicked();
            });
        }
        if !admin && needs_admin_count > 0 {
            let text = format!("{needs_admin_count} Update(s) brauchen Administratorrechte (Windows/Chocolatey).");
            banner(ui, &text, |ui| {
                acts.elevate = ui.add_enabled(!busy, egui::Button::new("Als Administrator neu starten")).clicked();
            });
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
                            if g.office {
                                ui.label(RichText::new("· Office erkannt").weak().small());
                            }
                        });
                        ui.add_space(2.0);
                        egui::Grid::new("apps")
                            .striped(true)
                            .num_columns(5)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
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
                                    .num_columns(5)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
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
                .on_hover_text("Startet unsichtbar im Infobereich (Tray) und sucht alle 6 Stunden nach Updates.")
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
            hint(ui, "Startet unsichtbar im Infobereich und sucht alle 6 Stunden nach Updates. Installiert wird nur auf Klick.");
        });

        section(ui, "Benachrichtigungen", |ui| {
            let mut on = !self.cfg.disable_notifications;
            if ui.checkbox(&mut on, "Windows-Benachrichtigungen anzeigen").changed() {
                match Config::modify(|c| c.disable_notifications = !on) {
                    Ok(c) => self.cfg = c,
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(ui, "Meldet neue Updates und das Ergebnis von Installationen – nur, wenn das Fenster geschlossen ist.");
            if ui.small_button("Testbenachrichtigung senden").clicked() {
                if let Err(e) = crate::notify::test() {
                    g.log(format!("Testbenachrichtigung fehlgeschlagen: {e:#}"));
                }
            }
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
                        g.log(if choco { "Chocolatey aktiviert" } else { "Chocolatey deaktiviert" });
                        acts.search = true; // Liste sofort aktualisieren
                    }
                    Err(e) => g.log(format!("Einstellung nicht gespeichert: {e:#}")),
                }
            }
            hint(ui, "Chocolatey-Updates brauchen Administratorrechte.");

            ui.add_space(4.0);
            let mut office = !self.cfg.disable_office;
            if ui
                .add_enabled(!busy, egui::Checkbox::new(&mut office, "Microsoft 365 / Office (Click-to-Run)"))
                .changed()
            {
                match Config::modify(|c| c.disable_office = !office) {
                    Ok(c) => {
                        self.cfg = c;
                        g.log(if office { "Office-Updates aktiviert" } else { "Office-Updates deaktiviert" });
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

    fn page_schedule(&mut self, ui: &mut egui::Ui, g: &mut Shared, busy: bool) {
        page_title(ui, "Automatisch installieren");

        let raw = self.sched_status.load(std::sync::atomic::Ordering::SeqCst);
        let status = raw == SCHED_YES;
        let protected = std::env::current_exe().is_ok_and(|e| sys::exe_is_protected(&e));

        section(ui, "Status", |ui| match raw {
            SCHED_YES => {
                ui.label(RichText::new("● Eingerichtet").color(GREEN));
            }
            SCHED_NO => {
                ui.label(RichText::new("○ Nicht eingerichtet").weak());
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(RichText::new("wird geprüft …").weak());
                });
            }
        });

        if !protected {
            banner(
                ui,
                "Aus Sicherheitsgründen nur möglich, wenn der Agent aus C:\\Program Files\\UpdateAgent läuft. \
                 Einmalig im Administrator-Terminal: update-agent setup – danach den Agenten von dort starten.",
                |_| {},
            );
            ui.add_space(6.0);
        }

        section(ui, "Zeitplan", |ui| {
            ui.add_enabled_ui(protected && !busy, |ui| {
                ui.horizontal(|ui| {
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
                    ui.add(egui::TextEdit::singleline(&mut self.sched_time).desired_width(50.0));
                    ui.label("Uhr");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let label = if status { "Ändern" } else { "Einrichten" };
                    if ui.button(label).clicked() {
                        let msg = match crate::validate_time(&self.sched_time)
                            .and_then(|_| schedule::create(&self.sched_time, self.sched_day))
                        {
                            Ok(()) => format!("Automatische Updates eingerichtet ({} um {})",
                                DAYS.iter().find(|(_, d)| *d == self.sched_day).map_or("täglich", |(n, _)| n),
                                self.sched_time),
                            Err(e) => format!("Einrichten fehlgeschlagen: {e:#}"),
                        };
                        g.log(msg);
                        self.refresh_schedule_status(ui.ctx());
                    }
                    if ui.add_enabled(status, egui::Button::new("Entfernen")).clicked() {
                        let msg = match schedule::remove() {
                            Ok(()) => "Automatische Updates entfernt".to_string(),
                            Err(e) => format!("Entfernen fehlgeschlagen: {e:#}"),
                        };
                        g.log(msg);
                        self.refresh_schedule_status(ui.ctx());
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
            egui::Grid::new("exclusions").striped(true).num_columns(2).show(ui, |ui| {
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
                let clicked = ui.add_enabled(!busy && !id.is_empty(), egui::Button::new("Hinzufügen")).clicked();
                if (clicked || enter) && !id.is_empty() && !busy {
                    acts.row.toggle_exclude = Some((id, true));
                    self.new_exclude.clear();
                }
            });
            hint(ui, "winget-ID (exakt, z. B. Mozilla.Firefox) oder Chocolatey-Paketname.");
        });
    }

    // ------------------------------------------------------------------
    // Einstellungen: Info
    // ------------------------------------------------------------------

    fn page_about(&mut self, ui: &mut egui::Ui, g: &Shared) {
        page_title(ui, "Info");
        let exe = std::env::current_exe().unwrap_or_default();
        let protected = sys::exe_is_protected(&exe);

        egui::Grid::new("about").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("Version").weak());
            ui.label(env!("CARGO_PKG_VERSION"));
            ui.end_row();

            ui.label(RichText::new("Rechte").weak());
            ui.label(if self.admin { "Administrator" } else { "Standardbenutzer" });
            ui.end_row();

            ui.label(RichText::new("Programm").weak());
            ui.vertical(|ui| {
                ui.label(exe.display().to_string());
                if protected {
                    ui.label(RichText::new("✓ geschützter Ort").color(GREEN).small());
                } else {
                    ui.label(
                        RichText::new("Benutzerordner – für den geplanten Task: update-agent setup")
                            .color(ORANGE)
                            .small(),
                    );
                }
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

            ui.label(RichText::new("Konfiguration").weak());
            ui.horizontal(|ui| {
                ui.label(store::config_path().display().to_string());
                if ui.small_button("Öffnen").clicked() {
                    if let Some(dir) = store::config_path().parent() {
                        open_path(dir);
                    }
                }
            });
            ui.end_row();

            ui.label(RichText::new("Log").weak());
            ui.horizontal(|ui| {
                ui.label(store::log_path().display().to_string());
                if ui.small_button("Öffnen").clicked() {
                    open_path(&store::log_path());
                }
            });
            ui.end_row();
        });
    }

    // ------------------------------------------------------------------
    // Aktionen nach dem Zeichnen (ohne gehaltene Sperre)
    // ------------------------------------------------------------------

    fn run_actions(&mut self, ctx: &egui::Context, acts: Actions) {
        let admin = self.admin;
        if let Some((id, exclude)) = acts.row.toggle_exclude {
            self.toggle_exclude(&id, exclude);
        }
        if let Some(up) = acts.row.load_versions {
            load_versions(&self.s, ctx, up);
        }
        if acts.search {
            start_job(&self.s, ctx, admin, search);
        }
        if acts.install {
            start_job(&self.s, ctx, admin, install);
        }
        if acts.reboot {
            let msg = match ps::schedule_reboot(60) {
                Ok(()) => "Neustart in 1 Minute (abbrechen: shutdown /a)".to_string(),
                Err(e) => format!("Neustart konnte nicht geplant werden: {e:#}"),
            };
            lock(&self.s).log(msg);
        }
        if acts.elevate {
            self.relaunch_as_admin();
        }
    }
}

// ----------------------------------------------------------------------
// Seite: Verlauf
// ----------------------------------------------------------------------

fn page_history(ui: &mut egui::Ui, g: &mut Shared) {
    page_title(ui, "Verlauf");
    ui.horizontal(|ui| {
        if ui.button("Logdatei öffnen").clicked() {
            open_path(&store::log_path());
        }
        if ui.button("Anzeige leeren").on_hover_text("Die Logdatei bleibt erhalten.").clicked() {
            g.log.clear();
        }
    });
    ui.add_space(6.0);
    log_view(ui, &g.log);
}

// ----------------------------------------------------------------------
// Bausteine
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
