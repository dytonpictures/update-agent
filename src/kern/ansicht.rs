//! Gemeinsame Navigation für kleine Fenster.
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Hash)]
pub enum Page {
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
            (Self::Updates, "Updates"),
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
