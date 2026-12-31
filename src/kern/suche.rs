//! Regeln für die Hintergrundsuche. Manuelle Suche und Installation sind unabhängig.
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Regeln {
    aktiv: bool,
    intervall_minuten: u16,
    akku: bool,
    von: u16,
    bis: u16,
    zweites_fenster: Option<[u16; 2]>,
}

impl Default for Regeln {
    fn default() -> Self {
        Self {
            aktiv: true,
            intervall_minuten: 360,
            akku: false,
            von: 0,
            bis: 0,
            zweites_fenster: None,
        }
    }
}

impl Regeln {
    pub fn faellig(&self, letzte: Option<SystemTime>, akku: bool, uhr: &str) -> bool {
        let Some((h, m)) = uhr.split_once(':') else {
            return false;
        };
        let (Ok(h), Ok(m)) = (h.parse::<u16>(), m.parse::<u16>()) else {
            return false;
        };
        if h >= 24 || m >= 60 {
            return false;
        }
        self.erlaubt(letzte.and_then(|t| t.elapsed().ok()), akku, h * 60 + m)
    }

    fn erlaubt(&self, vergangen: Option<Duration>, akku: bool, jetzt: u16) -> bool {
        if !self.aktiv || (akku && !self.akku) || self.von >= 1440 || self.bis >= 1440 {
            return false;
        }
        let passt = |[von, bis]: [u16; 2]| {
            if von < bis {
                (von..bis).contains(&jetzt)
            } else {
                jetzt >= von || jetzt < bis
            }
        };
        let im_fenster = passt([self.von, self.bis])
            || self
                .zweites_fenster
                .is_some_and(|[a, b]| a < 1440 && b < 1440 && a != b && passt([a, b]));
        let abstand = Duration::from_secs(u64::from(self.intervall_minuten.clamp(15, 1440)) * 60);
        im_fenster && vergangen.is_none_or(|d| d >= abstand)
    }

    pub fn kurztext(&self) -> String {
        if !self.aktiv {
            return "Hintergrundsuche aus".into();
        }
        let minuten = self.intervall_minuten.clamp(15, 1440);
        let mut text = if minuten.is_multiple_of(60) {
            format!("Alle {} h", minuten / 60)
        } else {
            format!("Alle {minuten} min")
        };
        if self.von != self.bis {
            let zeit = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
            text.push_str(&format!(" · {}–{}", zeit(self.von), zeit(self.bis)));
            if let Some([a, b]) = self.zweites_fenster {
                if a != b {
                    text.push_str(&format!(", {}–{}", zeit(a), zeit(b)));
                }
            }
        }
        if !self.akku {
            text.push_str(" · nur Netzbetrieb");
        }
        text
    }

    pub fn bearbeiten(&mut self, ui: &mut egui::Ui) -> bool {
        let vorher = *self;
        ui.checkbox(&mut self.aktiv, "Im Hintergrund nach Updates suchen");
        ui.add_enabled_ui(self.aktiv, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Alle");
                ui.add(
                    egui::DragValue::new(&mut self.intervall_minuten)
                        .range(15..=1440)
                        .suffix(" Minuten"),
                );
                ui.checkbox(&mut self.akku, "Auch im Akkubetrieb");
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Von");
                uhrzeit(ui, &mut self.von);
                ui.label("bis");
                uhrzeit(ui, &mut self.bis);
                ui.label("Ortszeit");
            });
            if self.von != self.bis {
                let mut aktiv = self.zweites_fenster.is_some();
                if ui.checkbox(&mut aktiv, "Zweites Suchfenster").changed() {
                    self.zweites_fenster = aktiv.then_some([1080, 1200]);
                }
                if let Some([a, b]) = &mut self.zweites_fenster {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Von");
                        uhrzeit(ui, a);
                        ui.label("bis");
                        uhrzeit(ui, b);
                        if a == b {
                            ui.weak("Zweites Fenster inaktiv");
                        }
                    });
                }
            }
            let text = match self.von.cmp(&self.bis) {
                std::cmp::Ordering::Equal => "Ganztägig",
                std::cmp::Ordering::Greater => "Über Mitternacht",
                std::cmp::Ordering::Less => "Täglich",
            };
            ui.weak(format!(
                "{text} · Verpasste Suchen werden nachgeholt, sobald die Regeln es erlauben."
            ));
        });
        if ui.small_button("Suchregeln zurücksetzen").clicked() {
            *self = Self::default();
        }
        *self != vorher
    }
}

fn uhrzeit(ui: &mut egui::Ui, minuten: &mut u16) {
    let (mut h, mut m) = (*minuten / 60, *minuten % 60);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add(
            egui::DragValue::new(&mut h)
                .range(0..=23)
                .min_decimals(0)
                .custom_formatter(|n, _| format!("{n:02.0}")),
        );
        ui.label(":");
        ui.add(
            egui::DragValue::new(&mut m)
                .range(0..=59)
                .custom_formatter(|n, _| format!("{n:02.0}")),
        );
    });
    *minuten = h.min(23) * 60 + m.min(59);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zwei_fenster() {
        let r = Regeln {
            von: 480,
            bis: 540,
            zweites_fenster: Some([1320, 60]),
            ..Default::default()
        };
        for uhr in ["08:00", "22:00", "00:59"] {
            assert!(r.faellig(None, false, uhr));
        }
        for uhr in ["09:00", "21:59", "01:00"] {
            assert!(!r.faellig(None, false, uhr));
        }
        assert!(!r.faellig(Some(SystemTime::now()), false, "22:30"));
    }
    #[test]
    fn altes_profil_und_akku() {
        let r: Regeln = serde_json::from_str("{}").unwrap();
        assert!(r.faellig(None, false, "08:00"));
        assert!(!r.faellig(None, true, "08:00"));
        assert!(!r.erlaubt(Some(Duration::from_secs(21599)), false, 0));
        assert!(r.erlaubt(Some(Duration::from_secs(21600)), false, 0));
        assert!(r.faellig(Some(SystemTime::now() + Duration::from_secs(600)), false, "23:59"));
    }
    #[test]
    fn fenster_und_pause() {
        let mut r = Regeln {
            von: 510,
            bis: 1080,
            akku: true,
            ..Default::default()
        };
        for (uhr, ja) in [
            ("08:29", false),
            ("08:30", true),
            ("17:59", true),
            ("18:00", false),
            ("24:00", false),
        ] {
            assert_eq!(r.faellig(None, true, uhr), ja);
        }
        std::mem::swap(&mut r.von, &mut r.bis);
        assert!(r.faellig(None, false, "00:01"));
        assert!(r.faellig(None, false, "18:00"));
        assert!(!r.faellig(None, false, "08:30"));
        r.aktiv = false;
        assert!(!r.faellig(None, false, "23:00"));
    }
}
