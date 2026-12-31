//! Update-Kanal des Agenten: welche Versionen er sich selbst installieren darf. Die Wahl liegt in einer Datei,
//! die nur ein Admin ändern kann (Windows: `kanal.txt` im Programmordner, Linux: `/etc/update-agent/kanal.txt`).
//! Eine Einstellung aus dem Benutzerprofil dürfte nur einschränken; „Beta“ gibt aber mehr frei – darum nie von dort.

/// Ein Update-Kanal. Weitere Kanäle kommen hier dazu; die Oberfläche zeigt die Auswahl nach `alle()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kanal {
    /// Nur freigegebene Versionen.
    #[default]
    Stabil,
    /// Auch Vorabversionen.
    Beta,
    EarlyAccess,
}

impl Kanal {
    /// Alle Kanäle in der Reihenfolge der Auswahlliste.
    pub fn alle() -> &'static [Kanal] {
        &[Kanal::Stabil, Kanal::Beta, Kanal::EarlyAccess]
    }

    /// Name für die Kommandozeile und die Kanal-Datei.
    pub fn name(self) -> &'static str {
        match self {
            Kanal::Stabil => "stable",
            Kanal::Beta => "beta",
            Kanal::EarlyAccess => "early-access",
        }
    }

    /// Beschriftung in der Oberfläche (einfache Sprache).
    pub fn anzeige(self) -> &'static str {
        match self {
            Kanal::Stabil => "Stabil",
            Kanal::Beta => "Beta",
            Kanal::EarlyAccess => "Early Access",
        }
    }

    /// Erst nach der Systemabfrage den gespeicherten Wert erneut lesen.
    pub fn auswahl(self, ui: &mut eframe::egui::Ui, erlaubt: bool) -> Option<Self> {
        let mut neu = self;
        ui.add_space(6.0);
        ui.strong("Update-Kanal");
        ui.add_enabled_ui(erlaubt, |ui| {
            ui.horizontal_wrapped(|ui| {
                for &k in Self::alle() {
                    ui.radio_value(&mut neu, k, k.anzeige());
                }
            });
        });
        ui.weak(match self {
            Self::Stabil => "Nur die neueste freigegebene Version.",
            Self::Beta => "Zusätzlich reguläre Vorabversionen vor der Freigabe.",
            Self::EarlyAccess => "Auch frühe Testversionen vor der Beta. Funktionen können noch unvollständig sein.",
        });
        ui.weak(if erlaubt {
            "Gilt für alle Benutzer. Ein Wechsel installiert keine ältere Version."
        } else {
            "Zum Wechseln muss der Agent installiert und bereit sein."
        });
        (erlaubt && neu != self).then_some(neu)
    }

    /// Darf dieser Kanal Vorabversionen installieren?
    pub fn vorabversionen(self) -> bool {
        self != Kanal::Stabil
    }

    /// Kanal aus dem Inhalt der Kanal-Datei; fehlt sie oder ist sie unbekannt, gilt der stabile Kanal.
    pub fn aus_datei(text: Option<&str>) -> Kanal {
        text.and_then(|t| Kanal::aus_name(t.trim())).unwrap_or(Kanal::Stabil)
    }

    /// Kanal aus einem Namen der Kommandozeile (`stable`, `beta`, `early-access`).
    pub fn aus_name(name: &str) -> Option<Kanal> {
        Kanal::alle()
            .iter()
            .copied()
            .find(|k| k.name().eq_ignore_ascii_case(name))
    }

    /// Inhalt der Kanal-Datei; `None` heißt: Datei löschen (stabil ist der Standard).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn dateiinhalt(self) -> Option<&'static str> {
        match self {
            Kanal::Stabil => None,
            Kanal::Beta => Some("beta\n"),
            Kanal::EarlyAccess => Some("early-access\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ohne_datei_oder_mit_unbekanntem_inhalt_ist_es_stabil() {
        assert_eq!(Kanal::aus_datei(None), Kanal::Stabil);
        assert_eq!(Kanal::aus_datei(Some("")), Kanal::Stabil);
        assert_eq!(Kanal::aus_datei(Some("nightly")), Kanal::Stabil);
        assert_eq!(Kanal::aus_datei(Some("stable\n")), Kanal::Stabil);
    }

    #[test]
    fn beta_wird_unabhaengig_von_schreibweise_und_zeilenende_erkannt() {
        assert_eq!(Kanal::aus_datei(Some("beta")), Kanal::Beta);
        assert_eq!(Kanal::aus_datei(Some("Beta\r\n")), Kanal::Beta);
        assert_eq!(Kanal::aus_datei(Some("  BETA  ")), Kanal::Beta);
    }

    #[test]
    fn datei_und_lesen_passen_zusammen() {
        for k in Kanal::alle() {
            assert_eq!(Kanal::aus_datei(k.dateiinhalt()), *k, "{}", k.name());
        }
        assert_eq!(Kanal::Stabil.dateiinhalt(), None);
        assert_eq!(Kanal::Beta.dateiinhalt(), Some("beta\n"));
    }

    #[test]
    fn namen_der_kommandozeile() {
        assert_eq!(Kanal::aus_name("beta"), Some(Kanal::Beta));
        assert_eq!(Kanal::aus_name("Stable"), Some(Kanal::Stabil));
        assert_eq!(Kanal::aus_name("nightly"), None);
        for k in Kanal::alle() {
            assert_eq!(Kanal::aus_name(k.name()), Some(*k));
        }
    }

    #[test]
    fn auswahlliste_ist_vollstaendig_und_eindeutig() {
        let alle = Kanal::alle();
        assert_eq!(alle, [Kanal::Stabil, Kanal::Beta, Kanal::EarlyAccess]);
        assert_eq!(alle[0], Kanal::Stabil, "der Standard steht oben");
        for k in alle {
            assert!(!k.anzeige().is_empty());
        }
        assert!(Kanal::Beta.vorabversionen());
        assert!(!Kanal::Stabil.vorabversionen());
    }
}
