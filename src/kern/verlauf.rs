//! Verlauf aus den beiden vorhandenen Protokollen. Die laufende Sitzung bleibt
//! separat, weil sie sich mit den gespeicherten Meldungen überschneidet.
use eframe::egui::{self, RichText};
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

const MIB: u64 = 1024 * 1024;
const GROESSEN: [u64; 3] = [1, 2, 5];
const PRO_SEITE: usize = 40;

fn erhoeht() -> bool {
    #[cfg(windows)]
    return crate::win::system::sys::is_admin();
    #[cfg(target_os = "linux")]
    return crate::linux::system::proc::is_root();
}

/// Die Einstellung gilt nur für das Benutzerkonto. Erhöhte Prozesse lesen
/// keine zusätzliche Datei im Benutzerordner.
pub fn grenze(pfad: &Path) -> u64 {
    if erhoeht() {
        return MIB;
    }
    let datei = pfad.with_extension("groesse.json");
    if !datei.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 16) {
        return MIB;
    }
    fs::File::open(datei)
        .ok()
        .and_then(|f| serde_json::from_reader::<_, u64>(f.take(16)).ok())
        .filter(|n| GROESSEN.contains(n))
        .unwrap_or(1)
        * MIB
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Stufe {
    Info,
    Warnung,
    Fehler,
}

impl Stufe {
    fn name(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Warnung => "Warnung",
            Self::Fehler => "Fehler",
        }
    }
}

#[derive(Serialize)]
struct Eintrag {
    zeit: String,
    quelle: &'static str,
    stufe: Stufe,
    meldung: String,
    installation: bool,
}

fn quelle(text: &str) -> &'static str {
    if text.starts_with("windows [")
        || text.starts_with("winupd ")
        || text.contains("windows update")
        || text.contains("windows-update")
    {
        return "Windows Update";
    }
    for wort in text.split(|c: char| !c.is_alphanumeric()) {
        match wort {
            "winget" => return "winget",
            "choco" | "chocolatey" => return "Chocolatey",
            "office" => return "Office",
            "apt" => return "apt",
            "snap" => return "Snap",
            "flatpak" => return "Flatpak",
            _ => {}
        }
    }
    "Update-Agent"
}

// Alte Logzeilen haben kein eigenes Feld für die Stufe. Die Zusammenfassung
// „0 fehlgeschlagen“ und das Öffnen des Fehlerberichts sind keine Fehler.
fn stufe(text: &str) -> Stufe {
    if text.starts_with("fehler ")
        || text.starts_with("fehler:")
        || text.contains("mit fehlern")
        || text.contains("unerwarteter fehler")
        || text.contains("nicht geklappt")
        || text.contains("konnte nicht")
        || text.contains("nicht gespeichert")
        || text
            .split_once("fehlgeschlagen")
            .is_some_and(|(vor, _)| vor.split_whitespace().next_back() != Some("0"))
    {
        Stufe::Fehler
    } else if [
        "warnung",
        "achtung",
        "übersprungen",
        "abgebrochen",
        "unvollständig",
        "nicht verfügbar",
        "neustart nötig",
    ]
    .iter()
    .any(|w| text.contains(w))
    {
        Stufe::Warnung
    } else {
        Stufe::Info
    }
}

impl Eintrag {
    fn neu(zeit: &str, meldung: &str) -> Self {
        let text = meldung.to_lowercase();
        let installation = [
            "ok ",
            "winupd ",
            "windows [",
            "installiert:",
            "installiert nach ",
            "nicht geklappt",
        ]
        .iter()
        .any(|s| text.starts_with(s))
            || meldung.starts_with("FEHLER  ")
            || text.contains("update-agent wurde von ")
            || text.contains("installiert – starte")
            || text.contains(" erfolgreich, ")
            || text.starts_with("fertig:") && text.contains("installiert");
        Self {
            zeit: zeit.into(),
            quelle: quelle(&text),
            stufe: stufe(&text),
            meldung: meldung.into(),
            installation,
        }
    }

    fn aus_sitzung(zeile: &str) -> Self {
        let (zeit, meldung) = zeile
            .split_once("  ")
            .filter(|(z, _)| z.contains(':'))
            .unwrap_or(("", zeile));
        Self::neu(zeit, meldung)
    }
}

fn einlesen(text: &str, eintraege: &mut Vec<Eintrag>) {
    let anfang = eintraege.len();
    for zeile in text.lines() {
        if let Some((zeit, meldung)) = zeile
            .strip_prefix('[')
            .and_then(|z| z.split_once("] "))
            .filter(|(z, _)| z.get(4..5) == Some("-") && z.get(10..11) == Some(" "))
        {
            eintraege.push(Eintrag::neu(zeit, meldung));
        } else if let Some(letzter) = eintraege[anfang..].last_mut() {
            letzter.meldung.push('\n');
            letzter.meldung.push_str(zeile);
        } else if !zeile.is_empty() {
            eintraege.push(Eintrag::neu("", zeile));
        }
    }
}

#[derive(Default)]
struct Archiv {
    zeilen: Vec<Eintrag>,
    hinweis: String,
    treffer: Option<Vec<usize>>,
}

impl Archiv {
    fn laden(pfad: &Path) -> Self {
        let mut archiv = Self::default();
        for datei in [pfad.with_added_extension("1"), pfad.to_owned()] {
            if let Err(e) = archiv.datei(&datei) {
                if e.kind() != io::ErrorKind::NotFound {
                    archiv.hinweis = format!("{} konnte nicht gelesen werden. {e}", datei.display());
                }
            }
        }
        archiv
    }

    fn datei(&mut self, pfad: &Path) -> io::Result<()> {
        if !pfad.symlink_metadata()?.is_file() {
            return Err(io::Error::other("Keine normale Datei."));
        }
        #[cfg(windows)]
        if !crate::win::system::sys::safe_to_write(pfad) {
            return Err(io::Error::other("Verknüpfung im Pfad."));
        }
        let mut datei = fs::File::open(pfad)?;
        // Auch bei fehlerhafter Rotation und fremden Dateien Speicher begrenzen.
        let limit = 6 * MIB;
        if datei.metadata()?.len() > limit {
            datei.seek(io::SeekFrom::End(-(limit as i64)))?;
            self.hinweis = "Sehr großes Protokoll. Nur der letzte Teil wird angezeigt.".into();
        }
        let mut bytes = Vec::new();
        datei.take(limit).read_to_end(&mut bytes)?;
        einlesen(&String::from_utf8_lossy(&bytes), &mut self.zeilen);
        Ok(())
    }
}

#[derive(Default, PartialEq, Clone)]
struct Filter {
    suche: String,
    datum: String,
    quelle: Option<&'static str>,
    stufe: Option<Stufe>,
    installationen: bool,
}

impl Filter {
    fn passt(&self, eintrag: &Eintrag, suche: &str) -> bool {
        (!self.installationen || eintrag.installation)
            && self.stufe.is_none_or(|s| s == eintrag.stufe)
            && self.quelle.is_none_or(|q| q == eintrag.quelle)
            && eintrag.zeit.starts_with(self.datum.trim())
            && (suche.is_empty() || eintrag.meldung.to_lowercase().contains(suche))
    }

    fn anzeigen(&mut self, ui: &mut egui::Ui, sitzung: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.suche)
                    .desired_width(165.0)
                    .hint_text("Meldungen durchsuchen"),
            );
            if !sitzung {
                ui.add(
                    egui::TextEdit::singleline(&mut self.datum)
                        .desired_width(105.0)
                        .hint_text("JJJJ-MM-TT"),
                )
                .on_hover_text("Datum, Monat oder Jahr, z. B. 2026-03");
            }
            egui::ComboBox::from_id_salt("quelle")
                .selected_text(self.quelle.unwrap_or("Alle Quellen"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.quelle, None, "Alle Quellen");
                    #[cfg(windows)]
                    let quellen = ["Update-Agent", "winget", "Chocolatey", "Office", "Windows Update"];
                    #[cfg(target_os = "linux")]
                    let quellen = ["Update-Agent", "apt", "Snap", "Flatpak"];
                    for q in quellen {
                        ui.selectable_value(&mut self.quelle, Some(q), q);
                    }
                });
            if ui.button("Filter zurücksetzen").clicked() {
                *self = Self::default();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.stufe, None, "Alle");
            for s in [Stufe::Info, Stufe::Warnung, Stufe::Fehler] {
                ui.selectable_value(&mut self.stufe, Some(s), s.name());
            }
            ui.checkbox(&mut self.installationen, "Nur Installationen");
        });
    }
}

fn csv_feld(text: &str) -> String {
    // Fremde Paketnamen und Fehlermeldungen dürfen keine Tabellenformeln auslösen.
    let text = text.replace(['\n', '\r', '\t', '\0'], " ").replace('"', "\"\"");
    let schutz = if text
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{schutz}{text}\"")
}

fn export(zeilen: &[&Eintrag], format: &str) -> String {
    if format == "json" {
        return serde_json::to_string_pretty(zeilen).expect("nur Text und boolesche Werte");
    }
    let mut ausgabe = String::new();
    if format == "csv" {
        ausgabe.push_str("Zeit;Quelle;Stufe;Meldung\r\n");
    }
    for z in zeilen {
        let felder = [&*z.zeit, z.quelle, z.stufe.name(), &*z.meldung];
        if format == "csv" {
            ausgabe.push_str(&felder.map(csv_feld).join(";"));
            ausgabe.push_str("\r\n");
        } else {
            ausgabe.push_str(&felder.join("  "));
            ausgabe.push('\n');
        }
    }
    ausgabe
}

fn speichern(pfad: &Path, format: &str, inhalt: &str) -> io::Result<PathBuf> {
    if erhoeht() || !pfad.is_absolute() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let zeit = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let ziel = pfad.with_file_name(format!("Verlauf-{zeit}.{format}"));
    let mut neu = OpenOptions::new();
    neu.create_new(true).write(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        neu.mode(0o600);
    }
    neu.open(&ziel)?.write_all(inhalt.as_bytes())?;
    Ok(ziel)
}

#[derive(Default)]
pub struct Verlauf {
    archiv: Archiv,
    laden: Option<mpsc::Receiver<Archiv>>,
    sitzung: bool,
    letzte_sitzung: Option<(usize, String)>,
    filter: Filter,
    seite: usize,
    groesse: u64,
    status: String,
}

impl Verlauf {
    fn aktualisieren(&mut self, ui: &egui::Ui, pfad: &Path, sitzung: &[String], neu: bool) {
        if let Some(empfang) = &self.laden {
            match empfang.try_recv() {
                Ok(archiv) => self.archiv = archiv,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => self.archiv.hinweis = "Verlauf konnte nicht geladen werden.".into(),
            }
            self.laden = None;
        }
        let stand = (sitzung.len(), sitzung.last().cloned().unwrap_or_default());
        if neu || self.letzte_sitzung.as_ref() != Some(&stand) {
            self.letzte_sitzung = Some(stand);
            self.groesse = grenze(pfad) / MIB;
            let (sender, empfang) = mpsc::channel();
            self.laden = Some(empfang);
            let ctx = ui.ctx().clone();
            let pfad = pfad.to_owned();
            std::thread::spawn(move || {
                let _ = sender.send(Archiv::laden(&pfad));
                ctx.request_repaint();
            });
        }
    }

    pub fn anzeigen(&mut self, ui: &mut egui::Ui, pfad: &Path, sitzung: &[String]) {
        let datei = pfad.is_absolute();
        let vorher = (self.sitzung, self.filter.clone());
        let schreiben = datei && !erhoeht();
        if datei {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.sitzung, false, "Gespeichert");
                ui.selectable_value(&mut self.sitzung, true, "Diese Sitzung");
                let neu = ui.add_enabled(self.laden.is_none(), egui::Button::new("Neu laden")).clicked();
                self.aktualisieren(ui, pfad, sitzung, neu);
                if self.laden.is_some() {
                    ui.weak("Wird geladen …");
                }
                ui.menu_button("Aufbewahrung", |ui| {
                    ui.set_max_width(285.0);
                    ui.label("Wenn das Protokoll voll ist, ersetzt es die vorherige Datei. Beide Dateien erscheinen im Verlauf.");
                    if schreiben {
                        ui.horizontal(|ui| {
                            for n in GROESSEN {
                                if ui.selectable_label(self.groesse == n, format!("{n} MiB")).clicked() {
                                    match super::konfig::speichern(&pfad.with_extension("groesse.json"), &n) {
                                        Ok(()) => {
                                            self.groesse = n;
                                            self.status = format!("Bis zu {n} MiB pro Datei für dieses Konto.");
                                        }
                                        Err(e) => self.status = format!("Größe nicht gespeichert. {e}"),
                                    }
                                    ui.close();
                                }
                            }
                        });
                    } else {
                        ui.label("Mit Administratorrechten gilt 1 MiB pro Datei.");
                    }
                });
            });
        } else {
            self.sitzung = true;
            ui.weak("Kein Protokollordner verfügbar. Hier siehst du diese Sitzung.");
        }
        if self.sitzung {
            self.filter.datum.clear();
        } else if !self.archiv.hinweis.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.archiv.hinweis);
        }
        self.filter.anzeigen(ui, self.sitzung);
        if vorher != (self.sitzung, self.filter.clone()) {
            self.archiv.treffer = None;
            self.seite = 0;
            self.status.clear();
        }
        let mut aktuell;
        let daten = if self.sitzung {
            aktuell = Archiv {
                zeilen: sitzung.iter().map(|z| Eintrag::aus_sitzung(z)).collect(),
                ..Archiv::default()
            };
            &mut aktuell
        } else {
            &mut self.archiv
        };
        let zeilen = &daten.zeilen;
        // Auch bei längeren Protokollen nur nach Änderungen neu suchen.
        let treffer = daten.treffer.get_or_insert_with(|| {
            let suche = self.filter.suche.trim().to_lowercase();
            (0..zeilen.len())
                .rev()
                .filter(|&i| self.filter.passt(&zeilen[i], &suche))
                .collect()
        });
        let ausgabe = |format| export(&treffer.iter().map(|&i| &zeilen[i]).collect::<Vec<_>>(), format);
        let seiten = treffer.len().div_ceil(PRO_SEITE).max(1);
        self.seite = self.seite.min(seiten - 1);
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("{} Treffer", treffer.len()));
            if seiten > 1 {
                if ui.add_enabled(self.seite > 0, egui::Button::new("Neuer")).clicked() {
                    self.seite -= 1;
                }
                ui.label(format!("{} / {seiten}", self.seite + 1));
                if ui
                    .add_enabled(self.seite + 1 < seiten, egui::Button::new("Älter"))
                    .clicked()
                {
                    self.seite += 1;
                }
            }
            if !treffer.is_empty() {
                ui.menu_button("Treffer exportieren", |ui| {
                    ui.set_max_width(300.0);
                    ui.label("Alle Treffer, auch auf anderen Seiten. Sie können persönliche Angaben enthalten.");
                    if schreiben {
                        ui.weak(format!("Speicherort: {}", pfad.parent().unwrap_or(pfad).display()));
                    }
                    for format in ["txt", "csv", "json"] {
                        ui.horizontal(|ui| {
                            ui.label(format.to_uppercase());
                            if ui.button("Kopieren").clicked() {
                                ui.ctx().copy_text(ausgabe(format));
                                self.status = "Treffer in die Zwischenablage kopiert.".into();
                                ui.close();
                            }
                            if schreiben && ui.button("Speichern").clicked() {
                                self.status = match speichern(pfad, format, &ausgabe(format)) {
                                    Ok(ziel) => format!("Gespeichert unter {}", ziel.display()),
                                    Err(e) => format!("Speichern fehlgeschlagen. {e}"),
                                };
                                ui.close();
                            }
                        });
                    }
                });
            }
        });
        if !self.status.is_empty() {
            ui.weak(&self.status);
        }
        ui.separator();
        if treffer.is_empty() && (self.laden.is_none() || self.sitzung) {
            ui.weak(if zeilen.is_empty() {
                "Noch keine Einträge."
            } else {
                "Keine Einträge passen zu den Filtern."
            });
        }
        egui::ScrollArea::vertical()
            .id_salt(("verlauf", self.seite, self.sitzung))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for &i in treffer.iter().skip(self.seite * PRO_SEITE).take(PRO_SEITE) {
                    let z = &zeilen[i];
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(&z.zeit);
                        ui.strong(z.quelle);
                        let name = RichText::new(z.stufe.name());
                        ui.label(match z.stufe {
                            Stufe::Fehler => name.color(ui.visuals().error_fg_color),
                            Stufe::Warnung => name.color(ui.visuals().warn_fg_color),
                            Stufe::Info => name.weak(),
                        });
                    });
                    ui.add(egui::Label::new(&z.meldung).wrap().selectable(true));
                    ui.separator();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protokolle_und_sitzung() {
        let mut zeilen = Vec::new();
        einlesen(
            "[2026-03-01 02:44:55] FEHLER  [winget] Test 1 -> 2\r\nGrund\r\n[2026-03-02 02:00:00 UTC] OK      apt: foo",
            &mut zeilen,
        );
        assert_eq!(zeilen.len(), 2);
        assert!(zeilen[0].meldung.ends_with("\nGrund"));
        assert_eq!(zeilen[1].quelle, "apt");
        assert!(zeilen[1].installation);
        let filter = Filter {
            suche: "GRUND".into(),
            datum: "2026-03-01".into(),
            quelle: Some("winget"),
            stufe: Some(Stufe::Fehler),
            installationen: true,
        };
        assert!(filter.passt(&zeilen[0], &filter.suche.to_lowercase()));
        assert!(!filter.passt(&zeilen[1], ""));
        assert_eq!(Eintrag::aus_sitzung("14:12  Achtung: Test").stufe, Stufe::Warnung);
        assert_eq!(
            Eintrag::aus_sitzung("14:12:03  Windows [OK] KB1").quelle,
            "Windows Update"
        );
    }

    #[test]
    fn rotation_vermischt_keine_mehrzeiligen_meldungen() {
        let mut zeilen = Vec::new();
        einlesen("[2026-03-01 02:44:55] Alt", &mut zeilen);
        einlesen("Ohne Zeit\n[2026-03-02 02:00:00 UTC] Neu", &mut zeilen);
        assert_eq!(
            zeilen.iter().rev().map(|z| z.meldung.as_str()).collect::<Vec<_>>(),
            ["Neu", "Ohne Zeit", "Alt"]
        );
    }

    #[test]
    fn zusammenfassung_und_warnungen() {
        assert_eq!(stufe("fertig: 10 erfolgreich, 0 fehlgeschlagen."), Stufe::Info);
        assert_eq!(stufe("fertig: 10 erfolgreich, 10 fehlgeschlagen."), Stufe::Fehler);
        assert_eq!(stufe("fehlerbericht im browser geöffnet."), Stufe::Info);
        assert_eq!(stufe("winupd  [mit fehlern] kb1"), Stufe::Fehler);
        assert_eq!(stufe("abgebrochen"), Stufe::Warnung);
    }

    #[test]
    fn export_entschaerft_formeln_und_erhaelt_json() {
        let z = Eintrag::neu("12:31", "\t =1;\"Test\"\n+2");
        assert_eq!(csv_feld(&z.meldung), "\"'  =1;\"\"Test\"\" +2\"");
        let json: serde_json::Value = serde_json::from_str(&export(&[&z], "json")).unwrap();
        assert_eq!(json[0]["meldung"], z.meldung);
        assert!(export(&[&z], "txt").contains(&z.meldung));
    }
}
