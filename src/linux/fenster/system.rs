//! Nur lesende Systemabfragen. Ein Fehler bei systemd darf die Paketliste nicht verdecken.

use crate::linux::system::proc;
use eframe::egui;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Default)]
pub struct System {
    abfrage: Option<Receiver<Daten>>,
    daten: Option<Daten>,
    filter: String,
    abgebrochen: bool,
}

struct Daten {
    stand: String,
    system: String,
    frei: Option<f64>,
    neustart: bool,
    akku: bool,
    quellen: Vec<(&'static str, bool)>,
    zeitplan: String,
    pakete: Option<Vec<Paket>>,
}

struct Paket {
    name: String,
    version: String,
}

fn paketliste(text: &str) -> Vec<Paket> {
    text.lines()
        .filter_map(|zeile| {
            let (name, version) = zeile.strip_prefix("installed\t")?.split_once('\t')?;
            if name.is_empty() || version.is_empty() {
                return None;
            }
            Some(Paket {
                name: name.into(),
                version: version.into(),
            })
        })
        .collect()
}

fn wert<'a>(text: &'a str, feld: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|zeile| zeile.strip_prefix(feld)?.strip_prefix('='))
        .filter(|s| !s.is_empty() && *s != "n/a")
}

/// Laufender Zustand und Start beim Hochfahren sind bei systemd unabhängig.
fn zeitplan(text: &str) -> String {
    match wert(text, "LoadState") {
        Some("not-found") => return "Der Zeitplan ist nicht installiert.".into(),
        Some("masked") => return "Der Zeitplan ist im System gesperrt.".into(),
        Some("loaded") => (),
        _ => return "Der Zeitplan konnte nicht gelesen werden.".into(),
    }
    let status = match wert(text, "ActiveState") {
        Some("active") => "Aktiv",
        Some("inactive") => "Ausgeschaltet",
        Some("failed") => "Fehler beim Start",
        _ => "Zustand unbekannt",
    };
    let autostart = match wert(text, "UnitFileState") {
        Some("enabled") => "beim Hochfahren eingeschaltet",
        Some("disabled" | "enabled-runtime") => "beim Hochfahren ausgeschaltet",
        _ => "Start beim Hochfahren unbekannt",
    };
    let letzter = wert(text, "LastTriggerUSec").unwrap_or("kein Start verzeichnet");
    let naechster = wert(text, "NextElapseUSecRealtime").unwrap_or("kein Termin verzeichnet");
    format!("{status} · {autostart}\nNächster Start: {naechster}\nLetzter Start: {letzter}")
}

fn timer_abfragen() -> String {
    let args = [
        "show",
        "--property=LoadState,ActiveState,UnitFileState,LastTriggerUSec,NextElapseUSecRealtime",
        "update-agent.timer",
    ];
    // Auch bei einer fehlenden Einheit liefert systemctl LoadState=not-found.
    match proc::output(proc::SYSTEMCTL, &args, Duration::from_secs(15), "systemctl") {
        Ok(out) if !out.stdout.is_empty() => zeitplan(&String::from_utf8_lossy(&out.stdout)),
        _ => "Die Zeitplanung von systemd ist nicht erreichbar.".into(),
    }
}

fn abfragen() -> Daten {
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = wert(&os, "PRETTY_NAME").unwrap_or("Linux").trim_matches(['"', '\'']);
    let system = format!("{name} · {}", std::env::consts::ARCH);
    let quellen = [("APT", proc::APT_GET), ("Snap", proc::SNAP), ("Flatpak", proc::FLATPAK)]
        .into_iter()
        .map(|(name, pfad)| (name, proc::available(pfad)))
        .collect();
    let frei = proc::output(
        "/usr/bin/df",
        &["-B1", "--output=avail", "/"],
        Duration::from_secs(10),
        "df",
    )
    .ok()
    .filter(|out| out.status.success())
    .and_then(|out| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .nth(1)?
            .trim()
            .parse::<u64>()
            .ok()
    })
    .map(|bytes| bytes as f64 / 1_073_741_824.0);
    let zeitplan = timer_abfragen();
    // Status statt Wunschzustand: auch zurückgehaltene Pakete sind installiert.
    let args = ["-W", r"-f=${db:Status-Status}\t${binary:Package}\t${Version}\n"];
    let pakete = proc::output("/usr/bin/dpkg-query", &args, Duration::from_secs(60), "dpkg-query")
        .ok()
        .filter(|out| out.status.success())
        .map(|out| paketliste(&String::from_utf8_lossy(&out.stdout)));
    Daten {
        stand: proc::local_time_hm(),
        system,
        frei,
        neustart: proc::reboot_required(),
        akku: proc::on_battery(),
        quellen,
        zeitplan,
        pakete,
    }
}

impl System {
    pub fn anzeigen(&mut self, ui: &mut egui::Ui) {
        if let Some(empfaenger) = &self.abfrage {
            match empfaenger.try_recv() {
                Ok(daten) => {
                    self.daten = Some(daten);
                    self.abfrage = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.abgebrochen = true;
                    self.abfrage = None;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("System");
            if self.abfrage.is_some() {
                ui.weak("Daten werden gelesen …");
            } else if (self.daten.is_none() && !self.abgebrochen) || ui.button("Neu laden").clicked() {
                let (sender, empfaenger) = mpsc::channel();
                self.abfrage = Some(empfaenger);
                self.abgebrochen = false;
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = sender.send(abfragen());
                    ctx.request_repaint();
                });
                ui.weak("Daten werden gelesen …");
            } else if let Some(daten) = &self.daten {
                ui.weak(format!("Stand {} Uhr", daten.stand));
            }
        });
        if self.abgebrochen {
            ui.label("Die Abfrage wurde abgebrochen. Bitte erneut laden.");
        }
        let Some(daten) = &self.daten else { return };
        ui.label(&daten.system);
        ui.horizontal_wrapped(|ui| {
            if let Some(frei) = daten.frei {
                ui.label(format!("{frei:.1} GiB frei auf /"));
            }
            if daten.akku {
                ui.label("Akkubetrieb");
            }
            if daten.neustart {
                ui.strong("Neustart erforderlich");
            } else {
                ui.label("Kein Neustart gemeldet");
            }
        });
        ui.separator();
        ui.strong("Automatische Updates");
        ui.label(&daten.zeitplan);
        ui.separator();
        ui.strong("Paketverwaltungen");
        ui.horizontal_wrapped(|ui| {
            for (name, vorhanden) in &daten.quellen {
                let status = if *vorhanden { "vorhanden" } else { "fehlt" };
                ui.label(format!("{name}: {status}"));
            }
        });
        ui.separator();
        ui.strong("Installierte Pakete (APT und dpkg)");
        let Some(pakete) = &daten.pakete else {
            ui.label("Die Paketliste konnte nicht gelesen werden.");
            return;
        };
        let geaendert = ui
            .add(egui::TextEdit::singleline(&mut self.filter).hint_text("Name oder Version suchen"))
            .changed();
        let suche = self.filter.trim().to_ascii_lowercase();
        let treffer: Vec<_> = pakete
            .iter()
            .filter(|p| suche.is_empty() || p.name.contains(&suche) || p.version.to_ascii_lowercase().contains(&suche))
            .collect();
        ui.weak(format!("{} von {}", treffer.len(), pakete.len()));
        let mut liste = egui::ScrollArea::vertical().id_salt("dpkg").max_height(280.0);
        if geaendert {
            liste = liste.vertical_scroll_offset(0.0);
        }
        liste.show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Body),
            treffer.len(),
            |ui, bereich| {
                for paket in &treffer[bereich] {
                    ui.add(egui::Label::new(format!("{}   {}", paket.name, paket.version)).truncate());
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installierte_pakete_mit_architektur_und_version() {
        let liste = paketliste("config-files\talt\t1\ninstalled\tliba:arm64\t2:1.0-1\ninstalled\t\t3\nkaputt");
        assert_eq!(liste.len(), 1);
        assert_eq!(liste[0].name, "liba:arm64");
        assert_eq!(liste[0].version, "2:1.0-1");
    }

    #[test]
    fn aktiv_auch_ohne_autostart() {
        let status = zeitplan("LoadState=loaded\nActiveState=active\nUnitFileState=disabled\nLastTriggerUSec=Sun 2025-01-05 03:15:00 CET\nNextElapseUSecRealtime=Sun 2025-01-12 03:21:00 CET");
        assert!(status.starts_with("Aktiv · beim Hochfahren ausgeschaltet"));
        assert!(status.contains("03:15:00 CET"));
        assert!(status.contains("03:21:00 CET"));
    }

    #[test]
    fn keine_erfundenen_termine() {
        assert!(zeitplan("LoadState=not-found").contains("nicht installiert"));
        let status = zeitplan("LoadState=loaded\nActiveState=inactive\nNextElapseUSecRealtime=n/a\nLastTriggerUSec=");
        assert!(status.contains("kein Termin"));
        assert!(status.contains("kein Start"));
    }
}
