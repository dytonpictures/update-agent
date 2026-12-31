//! Gemeinsame Navigation für kleine Fenster.
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Hash)]
pub enum Page {
    Dashboard,
    Queue,
    Agent,
    System,
    #[cfg(windows)]
    Packages,
    Updates,
    History,
    General,
    Schedule,
    Exclusions,
    About,
}

impl Page {
    pub fn kompakt(&mut self, ctx: &egui::Context, anzahl: usize, kanal: super::kanal::Kanal) -> bool {
        if ctx.screen_rect().width() >= 780.0 && ctx.screen_rect().height() >= 500.0 {
            return false;
        }
        let seiten = [
            (Self::Dashboard, "Dashboard"),
            (Self::Updates, "Updates"),
            (Self::Queue, "Warteschlange"),
            #[cfg(windows)]
            (Self::Packages, "Programme"),
            (Self::System, "System"),
            (Self::Agent, "Update-Agent"),
            (Self::History, "Verlauf"),
            (Self::General, "Allgemein"),
            (Self::Schedule, "Automatisch installieren"),
            (Self::Exclusions, "Ausschlüsse"),
            (Self::About, "Info"),
        ];
        egui::TopBottomPanel::top("kompakt").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Update-Agent");
                ui.separator();
                for (seite, titel) in seiten {
                    if ui.selectable_label(*self == seite, titel).clicked() {
                        *self = seite;
                    }
                }
                if anzahl > 0 {
                    ui.strong(crate::kern::text::count(anzahl, "Update"));
                }
                if kanal.vorabversionen() {
                    ui.label(kanal.anzeige());
                }
            });
            ui.add_space(5.0);
        });
        true
    }
}

/// Einheitliche Übersicht. Bei fehlgeschlagenen Abfragen kein grünes „Alles aktuell“.
pub struct Uebersicht<'a> {
    pub kanal: super::kanal::Kanal,
    pub offen: usize,
    pub zuletzt: Option<&'a str>,
    pub aufgabe: Option<&'a str>,
    pub unvollstaendig: bool,
    pub regeln: &'a super::suche::Regeln,
}

impl Uebersicht<'_> {
    pub fn anzeigen(&self, ui: &mut egui::Ui, spinner: impl FnOnce(&mut egui::Ui)) {
        let (titel, farbe) = if let Some(msg) = self.aufgabe {
            (msg.to_owned(), ui.visuals().strong_text_color())
        } else if self.zuletzt.is_none() {
            ("Noch nicht gesucht".into(), ui.visuals().strong_text_color())
        } else if self.offen > 0 {
            (
                format!("{} verfügbar", super::text::count(self.offen, "Update")),
                ui.visuals().strong_text_color(),
            )
        } else if self.unvollstaendig {
            ("Suche unvollständig".into(), ui.visuals().warn_fg_color)
        } else {
            (
                "✓ Alles aktuell".into(),
                if ui.visuals().dark_mode {
                    egui::Color32::from_rgb(93, 211, 156)
                } else {
                    egui::Color32::from_rgb(16, 108, 68)
                },
            )
        };
        egui::Frame::group(ui.style())
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if self.aufgabe.is_some() {
                        spinner(ui);
                    }
                    ui.label(egui::RichText::new(titel).size(18.0).strong().color(farbe));
                    ui.separator();
                    ui.label(format!("{} · v{}", self.kanal.anzeige(), crate::VERSION));
                });
                ui.horizontal_wrapped(|ui| {
                    if let Some(zeit) = self.zuletzt {
                        ui.label(format!("Letzte Suche {zeit}"));
                        ui.separator();
                    }
                    ui.label(self.regeln.kurztext());
                });
                if self.unvollstaendig && self.aufgabe.is_none() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Nicht alle Quellen erreichbar. Details im Verlauf.",
                    );
                }
            });
    }
}

/// Freigaben aus dem mit der Anwendung ausgelieferten Änderungsprotokoll.
pub fn versionen(ui: &mut egui::Ui) {
    ui.heading("Versionsverlauf");
    for (index, teil) in include_str!("../../CHANGELOG.md").split("\n## ").skip(1).enumerate() {
        let Some((version, inhalt)) = teil.split_once('\n') else {
            continue;
        };
        egui::CollapsingHeader::new(format!("Version {}", version.trim()))
            .default_open(index == 0)
            .show(ui, |ui| {
                for zeile in inhalt.lines().map(str::trim).filter(|s| !s.is_empty()) {
                    let text = zeile.replace("**", "").replace('`', "");
                    if let Some(t) = text.strip_prefix("### ") {
                        ui.add_space(5.);
                        ui.strong(t);
                    } else {
                        ui.label(text);
                    }
                }
            });
    }
}

pub fn design(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Darstellung");
        let mut theme = ui.ctx().options(|o| o.theme_preference);
        let vorher = theme;
        ui.selectable_value(&mut theme, egui::ThemePreference::System, "System");
        ui.selectable_value(&mut theme, egui::ThemePreference::Light, "Hell");
        ui.selectable_value(&mut theme, egui::ThemePreference::Dark, "Dunkel");
        if vorher != theme {
            ui.ctx().set_theme(theme);
        }
    });
    ui.separator();
}

/// Gemeinsame, auf die Fensterbreite reagierende Startseite.
impl Uebersicht<'_> {
    pub fn dashboard(
        &self,
        ui: &mut egui::Ui,
        page: &mut Page,
        auswahl: usize,
        neustart: bool,
        agent: Option<&str>,
    ) -> bool {
        ui.heading("Dashboard");
        ui.add_space(10.);
        self.anzeigen(ui, |_| {});
        ui.add_space(12.);
        let tiles = [
            (Page::Updates, "Updates", format!("{} offen", self.offen)),
            (Page::Queue, "Warteschlange", format!("{auswahl} ausgewählt")),
            (
                Page::Agent,
                "Update-Agent",
                agent.map_or_else(|| self.kanal.anzeige().into(), |v| format!("v{v} verfügbar")),
            ),
        ];
        let n = if ui.available_width() >= 510. { 3 } else { 1 };
        for row in tiles.chunks(n) {
            ui.columns(n, |cols| {
                for (col, (seite, titel, text)) in cols.iter_mut().zip(row) {
                    let label = egui::RichText::new(format!("{titel}\n{text}")).size(15.);
                    if col
                        .add_sized([col.available_width(), 64.], egui::Button::new(label))
                        .clicked()
                    {
                        *page = *seite;
                    }
                }
            });
            ui.add_space(4.);
        }
        if neustart {
            ui.colored_label(ui.visuals().warn_fg_color, "Ein Neustart steht aus.");
        }
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            let suchen = ui
                .add_enabled(self.aufgabe.is_none(), egui::Button::new("Jetzt suchen"))
                .clicked();
            if ui.button("Zeitplan").clicked() {
                *page = Page::Schedule;
            }
            if ui.button("Diagnose").clicked() {
                *page = Page::System;
            }
            if ui.button("Verlauf").clicked() {
                *page = Page::History;
            }
            suchen
        })
        .inner
    }
}
