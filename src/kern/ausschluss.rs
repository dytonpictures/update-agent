//! Programme, die nie aktualisiert werden sollen.

/// Kennungen der ausgeschlossenen Programme; Groß-/Kleinschreibung ist egal.
pub struct Ausschluesse<'a>(pub &'a [String]);

impl Ausschluesse<'_> {
    pub fn enthaelt(&self, id: &str) -> bool {
        self.0.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}

/// Wie viele Schritte sich rückgängig machen lassen.
const RUECKGAENGIG_TIEFE: usize = 20;

/// Die Liste, die Nutzer bearbeiten: sauber (sortiert, ohne Doppelte und Leere), mehrere Einträge auf einmal,
/// letzter Schritt rückgängig. Sie darf nur einschränken – ausgeschlossen wird nie mehr, als der Nutzer wählt.
#[allow(dead_code)] // Die Fenster binden sie mit Ticket 19 an.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ausschlussliste {
    eintraege: Vec<String>,
    verlauf: Vec<Vec<String>>,
}

#[allow(dead_code)] // Die Fenster binden sie mit Ticket 19 an.
impl Ausschlussliste {
    pub fn new(eintraege: &[String]) -> Self {
        Self {
            eintraege: sauber(eintraege),
            verlauf: Vec::new(),
        }
    }

    /// Die saubere Liste für die Anzeige.
    pub fn eintraege(&self) -> &[String] {
        &self.eintraege
    }

    /// Nimmt mehrere Kennungen auf; gibt zurück, wie viele wirklich neu sind.
    pub fn hinzufuegen(&mut self, ids: &[String]) -> usize {
        let davor = self.eintraege.len();
        let mut neu = self.eintraege.clone();
        neu.extend_from_slice(ids);
        self.uebernehmen(sauber(&neu));
        self.eintraege.len() - davor
    }

    /// Gibt mehrere Kennungen wieder frei; gibt zurück, wie viele es waren.
    pub fn entfernen(&mut self, ids: &[String]) -> usize {
        let davor = self.eintraege.len();
        let rest: Vec<String> = self
            .eintraege
            .iter()
            .filter(|e| !ids.iter().any(|id| id.trim().eq_ignore_ascii_case(e)))
            .cloned()
            .collect();
        self.uebernehmen(rest);
        davor - self.eintraege.len()
    }

    pub fn kann_rueckgaengig(&self) -> bool {
        !self.verlauf.is_empty()
    }

    /// Macht den letzten Schritt rückgängig; `false`, wenn es keinen gibt.
    pub fn rueckgaengig(&mut self) -> bool {
        match self.verlauf.pop() {
            Some(davor) => {
                self.eintraege = davor;
                true
            }
            None => false,
        }
    }

    pub fn als_ausschluesse(&self) -> Ausschluesse<'_> {
        Ausschluesse(&self.eintraege)
    }

    /// Setzt die neue Liste und merkt den alten Stand – aber nur, wenn sich etwas geändert hat.
    fn uebernehmen(&mut self, neu: Vec<String>) {
        if neu == self.eintraege {
            return;
        }
        if self.verlauf.len() == RUECKGAENGIG_TIEFE {
            self.verlauf.remove(0);
        }
        self.verlauf.push(std::mem::replace(&mut self.eintraege, neu));
    }
}

/// Ohne Leerzeichen am Rand, ohne Leere und Doppelte (Groß-/Kleinschreibung egal, die erste Schreibweise
/// bleibt), sortiert wie die Anzeige.
fn sauber(ids: &[String]) -> Vec<String> {
    let mut liste: Vec<String> = Vec::new();
    for id in ids.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
        if !liste.iter().any(|e| e.eq_ignore_ascii_case(id)) {
            liste.push(id.to_string());
        }
    }
    liste.sort_by_key(|e| e.to_lowercase());
    liste
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn liste_ist_sauber_sortiert_ohne_doppelte_und_leere() {
        let l = Ausschlussliste::new(&v(&["vlc", " Firefox ", "", "FIREFOX", "gimp", "  "]));
        assert_eq!(l.eintraege(), ["Firefox", "gimp", "vlc"]);
    }

    #[test]
    fn mehrere_auf_einmal_hinzufuegen() {
        let mut l = Ausschlussliste::new(&v(&["vlc"]));
        assert_eq!(l.hinzufuegen(&v(&["gimp", "VLC", "firefox", "gimp", ""])), 2);
        assert_eq!(l.eintraege(), ["firefox", "gimp", "vlc"]);
        assert!(l.als_ausschluesse().enthaelt("GIMP"));
    }

    #[test]
    fn mehrere_auf_einmal_entfernen() {
        let mut l = Ausschlussliste::new(&v(&["firefox", "gimp", "vlc"]));
        assert_eq!(l.entfernen(&v(&["GIMP", "vlc", "unbekannt"])), 2);
        assert_eq!(l.eintraege(), ["firefox"]);
    }

    #[test]
    fn rueckgaengig_stellt_den_stand_davor_wieder_her() {
        let mut l = Ausschlussliste::new(&v(&["firefox"]));
        assert!(!l.kann_rueckgaengig());
        l.hinzufuegen(&v(&["gimp", "vlc"]));
        l.entfernen(&v(&["firefox", "gimp"]));
        assert_eq!(l.eintraege(), ["vlc"]);
        assert!(l.rueckgaengig());
        assert_eq!(l.eintraege(), ["firefox", "gimp", "vlc"]);
        assert!(l.rueckgaengig());
        assert_eq!(l.eintraege(), ["firefox"]);
        assert!(!l.rueckgaengig(), "nichts mehr zurückzunehmen");
        assert!(!l.kann_rueckgaengig());
    }

    #[test]
    fn schritte_ohne_wirkung_landen_nicht_im_verlauf() {
        let mut l = Ausschlussliste::new(&v(&["firefox"]));
        assert_eq!(l.hinzufuegen(&v(&["FIREFOX"])), 0);
        assert_eq!(l.entfernen(&v(&["gimp"])), 0);
        assert!(!l.kann_rueckgaengig());
    }

    #[test]
    fn verlauf_ist_begrenzt() {
        let mut l = Ausschlussliste::default();
        for i in 0..(RUECKGAENGIG_TIEFE + 5) {
            l.hinzufuegen(&[format!("p{i}")]);
        }
        let mut schritte = 0;
        while l.rueckgaengig() {
            schritte += 1;
        }
        assert_eq!(schritte, RUECKGAENGIG_TIEFE);
        assert_eq!(l.eintraege().len(), 5, "die ältesten Schritte bleiben bestehen");
    }
}
