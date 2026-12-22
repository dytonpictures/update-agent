//! Update-Kanal des Agenten: welche Versionen er sich selbst installieren darf. Die Wahl liegt in einer Datei,
//! die nur ein Admin ändern kann (Windows: `kanal.txt` im Programmordner, Linux: `/etc/update-agent/kanal.txt`).
//! Eine Einstellung aus dem Benutzerprofil dürfte nur einschränken; „Beta“ gibt aber mehr frei – darum nie von dort.

/// Ein Update-Kanal. Weitere Kanäle kommen hier dazu; die Oberfläche zeigt die Auswahl nach `alle()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kanal {
    /// Nur freigegebene Versionen.
    Stabil,
    /// Auch Vorabversionen.
    Beta,
}

impl Kanal {
    /// Alle Kanäle in der Reihenfolge der Auswahlliste.
    #[allow(dead_code)] // Die Oberfläche zeigt die Auswahl mit Ticket 20.
    pub fn alle() -> &'static [Kanal] {
        &[Kanal::Stabil, Kanal::Beta]
    }

    /// Name für die Kommandozeile und die Kanal-Datei.
    pub fn name(self) -> &'static str {
        match self {
            Kanal::Stabil => "stable",
            Kanal::Beta => "beta",
        }
    }

    /// Beschriftung in der Oberfläche (einfache Sprache).
    #[allow(dead_code)] // Die Oberfläche zeigt die Auswahl mit Ticket 20.
    pub fn anzeige(self) -> &'static str {
        match self {
            Kanal::Stabil => "Stabil (nur freigegebene Versionen)",
            Kanal::Beta => "Beta (auch Vorabversionen)",
        }
    }

    /// Darf dieser Kanal Vorabversionen installieren?
    pub fn vorabversionen(self) -> bool {
        self == Kanal::Beta
    }

    /// Kanal aus dem Inhalt der Kanal-Datei; fehlt sie oder ist sie unbekannt, gilt der stabile Kanal.
    pub fn aus_datei(text: Option<&str>) -> Kanal {
        text.and_then(|t| Kanal::aus_name(t.trim())).unwrap_or(Kanal::Stabil)
    }

    /// Kanal aus einem Namen der Kommandozeile (`stable`, `beta`).
    pub fn aus_name(name: &str) -> Option<Kanal> {
        Kanal::alle()
            .iter()
            .copied()
            .find(|k| k.name().eq_ignore_ascii_case(name))
    }

    /// Inhalt der Kanal-Datei; `None` heißt: Datei löschen (stabil ist der Standard).
    #[cfg_attr(not(windows), allow(dead_code))] // Unter Linux schreibt `set_beta` die Datei selbst.
    pub fn dateiinhalt(self) -> Option<&'static str> {
        match self {
            Kanal::Stabil => None,
            Kanal::Beta => Some("beta\n"),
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
        assert_eq!(alle, [Kanal::Stabil, Kanal::Beta]);
        assert_eq!(alle[0], Kanal::Stabil, "der Standard steht oben");
        for k in alle {
            assert!(!k.anzeige().is_empty());
        }
        assert!(Kanal::Beta.vorabversionen());
        assert!(!Kanal::Stabil.vorabversionen());
    }
}
