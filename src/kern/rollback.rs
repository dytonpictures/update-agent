//! Rückweg nach einem In-place-Update: Wann ein Rechner auf die gesicherte Version zurückgeht und welche
//! Versionen er danach nicht mehr annimmt. Nur Entscheidungen und Dateiformate – gelesen und geschrieben wird
//! je System (Windows: `Program Files\UpdateAgent\`, Linux: `/var/cache/update-agent/`, `/etc/update-agent/`).
//!
//! Sicherheitsregeln, die die Funktionen hier schon erzwingen:
//! - Zurück geht es nur auf eine **ältere** gesicherte Version, nie auf dieselbe oder eine neuere.
//! - Die Sperrliste kann nur **einschränken** (Versionen nicht installieren), nie etwas freigeben.
//! - Alles, was aus einer Datei kommt, wird als Versionsnummer geprüft (Ziffern und Punkte), sonst ignoriert.

use super::version::{compare_versions, is_newer};
use std::cmp::Ordering;

/// So oft darf der Wächter (Task, Timer) die neue Version ohne Start-Marke erleben, bevor er zurückrollt.
/// Ein einzelner Lauf reicht nicht: Direkt nach dem Update ist die Marke noch gar nicht geschrieben.
pub const GRENZE_FEHLVERSUCHE: u32 = 2;

/// Was der Wächter auf dem Rechner vorfindet.
#[derive(Debug, Clone, Copy)]
pub struct Zustand<'a> {
    /// Version der installierten Datei.
    pub laufend: &'a str,
    /// Version, die beim letzten gelungenen Start die Marke geschrieben hat.
    pub gestartet_ok: Option<&'a str>,
    /// Version der gesicherten Datei.
    pub sicherung: Option<&'a str>,
    /// Wie oft der Wächter die installierte Version schon ohne Marke angetroffen hat.
    pub fehlversuche: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Entscheidung {
    /// Die installierte Version ist gestartet: nichts zu tun.
    Nichts,
    /// Noch keine Marke, aber auch noch nicht oft genug: weiter beobachten.
    Abwarten,
    /// Zurück auf diese gesicherte Version.
    ZurueckAuf(String),
    /// Die Version startet nicht, aber es gibt keine Sicherung.
    KeineSicherung,
    /// Die Sicherung ist nicht älter als die installierte Version: nie dorthin zurück.
    SicherungUnbrauchbar,
}

/// Entscheidet, ob zurückgerollt wird.
pub fn entscheiden(z: &Zustand) -> Entscheidung {
    if z.gestartet_ok
        .is_some_and(|ok| compare_versions(ok, z.laufend) == Ordering::Equal)
    {
        return Entscheidung::Nichts;
    }
    if z.fehlversuche < GRENZE_FEHLVERSUCHE {
        return Entscheidung::Abwarten;
    }
    match z.sicherung {
        None => Entscheidung::KeineSicherung,
        // Nur auf eine echt ältere, gültige Version: sonst ließe sich der Agent auf eine neuere, gleiche oder
        // eine Vorabversion "zurücksetzen".
        Some(s) if gueltige_version(s).is_some() && is_newer(z.laufend, s) => Entscheidung::ZurueckAuf(s.to_string()),
        Some(_) => Entscheidung::SicherungUnbrauchbar,
    }
}

/// Eine Versionsnummer aus einer Datei: nur Ziffern und Punkte (Vorabversionen werden nie installiert).
pub fn gueltige_version(text: &str) -> Option<String> {
    let t = text.trim();
    let ok = !t.is_empty()
        && t.split('.')
            .all(|teil| !teil.is_empty() && teil.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| t.to_string())
}

/// Die Sperrliste lesen: eine Version je Zeile, Leerzeilen und `#`-Zeilen zählen nicht.
pub fn sperren_lesen(text: &str) -> Vec<String> {
    text.lines()
        .filter(|zeile| !zeile.trim_start().starts_with('#'))
        .filter_map(gueltige_version)
        .collect()
}

/// Ist diese Version gesperrt (Vergleich nach Zahlen: `0.4.10` = `0.04.10`)?
pub fn ist_gesperrt(version: &str, gesperrt: &[String]) -> bool {
    gesperrt.iter().any(|g| compare_versions(g, version) == Ordering::Equal)
}

/// Die Liste mit einer weiteren gesperrten Version (ohne Doppelte); ungültige Eingaben ändern nichts.
pub fn mit_sperre(gesperrt: &[String], version: &str) -> Vec<String> {
    let mut liste = gesperrt.to_vec();
    if let Some(v) = gueltige_version(version) {
        if !ist_gesperrt(&v, gesperrt) {
            liste.push(v);
        }
    }
    liste
}

/// Die Liste als Dateiinhalt.
pub fn sperren_text(gesperrt: &[String]) -> String {
    gesperrt.iter().map(|v| format!("{v}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z<'a>(laufend: &'a str, ok: Option<&'a str>, sicherung: Option<&'a str>, fehl: u32) -> Zustand<'a> {
        Zustand {
            laufend,
            gestartet_ok: ok,
            sicherung,
            fehlversuche: fehl,
        }
    }

    #[test]
    fn gestartete_version_bleibt() {
        assert_eq!(
            entscheiden(&z("0.4.10", Some("0.4.10"), Some("0.4.9"), 0)),
            Entscheidung::Nichts
        );
        // Auch wenn die Marke noch Fehlversuche aus einer früheren Zeit kennt.
        assert_eq!(
            entscheiden(&z("0.4.10", Some("0.4.10"), Some("0.4.9"), 5)),
            Entscheidung::Nichts
        );
        // Zahlenvergleich statt Text: 0.04.10 ist 0.4.10.
        assert_eq!(
            entscheiden(&z("0.4.10", Some("0.04.10"), None, 9)),
            Entscheidung::Nichts
        );
    }

    #[test]
    fn ohne_marke_wird_erst_abgewartet() {
        for fehl in 0..GRENZE_FEHLVERSUCHE {
            assert_eq!(
                entscheiden(&z("0.4.10", Some("0.4.9"), Some("0.4.9"), fehl)),
                Entscheidung::Abwarten
            );
        }
        // Marke einer anderen Version zählt nicht, ganz ohne Marke ebenso.
        assert_eq!(
            entscheiden(&z("0.4.10", None, Some("0.4.9"), 0)),
            Entscheidung::Abwarten
        );
    }

    #[test]
    fn nach_der_grenze_geht_es_auf_die_sicherung_zurueck() {
        let d = entscheiden(&z("0.4.10", Some("0.4.9"), Some("0.4.9"), GRENZE_FEHLVERSUCHE));
        assert_eq!(d, Entscheidung::ZurueckAuf("0.4.9".into()));
        assert_eq!(
            entscheiden(&z("0.4.10", None, Some("0.4.3"), GRENZE_FEHLVERSUCHE + 7)),
            Entscheidung::ZurueckAuf("0.4.3".into())
        );
    }

    #[test]
    fn ohne_sicherung_gibt_es_kein_zurueck() {
        assert_eq!(
            entscheiden(&z("0.4.10", None, None, GRENZE_FEHLVERSUCHE)),
            Entscheidung::KeineSicherung
        );
        // Vor der Grenze wird auch dann nur abgewartet.
        assert_eq!(entscheiden(&z("0.4.10", None, None, 0)), Entscheidung::Abwarten);
    }

    #[test]
    fn nie_auf_dieselbe_oder_eine_neuere_version() {
        for sicherung in ["0.4.10", "0.4.11", "0.5.0", "0.4.10-beta"] {
            let d = entscheiden(&z("0.4.10", None, Some(sicherung), GRENZE_FEHLVERSUCHE));
            assert_eq!(d, Entscheidung::SicherungUnbrauchbar, "Sicherung {sicherung}");
        }
    }

    #[test]
    fn versionsnummern_aus_dateien_werden_geprueft() {
        assert_eq!(gueltige_version("0.4.10\n"), Some("0.4.10".into()));
        assert_eq!(gueltige_version("  1.2  "), Some("1.2".into()));
        for schlecht in [
            "",
            "  ",
            "0.4.10-beta",
            "v0.4.10",
            "../../etc",
            "0.4.10 0.4.11",
            "0..4",
            ".4",
            "4.",
            "a.b",
        ] {
            assert_eq!(gueltige_version(schlecht), None, "{schlecht:?}");
        }
    }

    #[test]
    fn sperrliste_wird_gelesen() {
        let text = "# schlechte Versionen\n0.4.10\n\n  0.5.1  \nkaputt\n0.4.10-beta\n";
        assert_eq!(sperren_lesen(text), vec!["0.4.10".to_string(), "0.5.1".to_string()]);
        assert!(sperren_lesen("").is_empty());
    }

    #[test]
    fn gesperrte_version_wird_nach_zahlen_erkannt() {
        let liste = vec!["0.4.10".to_string()];
        assert!(ist_gesperrt("0.4.10", &liste));
        assert!(ist_gesperrt("0.04.10", &liste));
        assert!(!ist_gesperrt("0.4.1", &liste));
        assert!(!ist_gesperrt("0.4.11", &liste), "nur genau diese Version");
        assert!(!ist_gesperrt("0.4.10", &[]));
    }

    #[test]
    fn sperre_hinzufuegen_ohne_doppelte_und_ohne_muell() {
        let liste = mit_sperre(&[], "0.4.10");
        assert_eq!(liste, vec!["0.4.10".to_string()]);
        assert_eq!(mit_sperre(&liste, "0.04.10"), liste, "schon enthalten");
        assert_eq!(
            mit_sperre(&liste, "0.4.11"),
            vec!["0.4.10".to_string(), "0.4.11".to_string()]
        );
        assert_eq!(mit_sperre(&liste, "../x"), liste, "ungültig: unverändert");
    }

    #[test]
    fn sperrliste_hin_und_zurueck() {
        let liste = vec!["0.4.10".to_string(), "0.5.1".to_string()];
        assert_eq!(sperren_lesen(&sperren_text(&liste)), liste);
        assert_eq!(sperren_text(&[]), "");
    }
}
