//! Der gemeinsame Ablauf über alle Quellen.

use super::ausschluss::Ausschluesse;
use super::quelle::Quelle;
use super::update::{QuellenName, Schluessel, Update};

/// Alles, was eine Suche ergeben hat.
#[derive(Debug, Default)]
pub struct Fund {
    pub updates: Vec<Update>,
    /// Fehler einzelner Quellen (die anderen wurden trotzdem gesucht).
    pub fehler: Vec<(QuellenName, String)>,
}

/// Was aus einem einzelnen Update wurde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ergebnis {
    Fertig,
    Fehlgeschlagen(String),
}

/// Die Updates, die installiert werden sollen.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Auswahl(pub Vec<Schluessel>);

/// Die Ergebnisse eines ganzen Installationslaufs, in der Reihenfolge der Quellen.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bericht(pub Vec<(Schluessel, Ergebnis)>);

/// Was während der Installation gemeldet wird.
#[derive(Debug, PartialEq, Eq)]
pub enum Ereignis<'a> {
    /// Eine Quelle beginnt mit diesen Kennungen.
    Beginn(QuellenName, &'a [String]),
    /// Eine Quelle ist fertig.
    Ende(QuellenName, &'a [(String, Ergebnis)]),
}

/// Die ausgewählten Updates quellenweise installieren. Quellen ohne Auswahl werden übergangen.
pub fn installieren(quellen: &[&dyn Quelle], auswahl: &Auswahl, melden: &dyn Fn(Ereignis)) -> Bericht {
    let mut bericht = Bericht::default();
    for q in quellen {
        let name = q.name();
        let ids: Vec<String> = auswahl
            .0
            .iter()
            .filter(|s| s.quelle == name)
            .map(|s| s.id.clone())
            .collect();
        if ids.is_empty() {
            continue;
        }
        melden(Ereignis::Beginn(name, &ids));
        let ergebnisse = q.installieren(&ids);
        melden(Ereignis::Ende(name, &ergebnisse));
        bericht.0.extend(
            ergebnisse
                .into_iter()
                .map(|(id, e)| (Schluessel { quelle: name, id }, e)),
        );
    }
    bericht
}

/// Erst alle in einem Aufruf installieren (schnell). Scheitert das, jedes einzeln versuchen,
/// damit ein kaputtes Update die anderen nicht aufhält.
pub fn erst_zusammen_dann_einzeln(
    ids: &[String],
    alle: &dyn Fn(&[String]) -> anyhow::Result<()>,
    eins: &dyn Fn(&[String]) -> anyhow::Result<()>,
) -> Vec<(String, Ergebnis)> {
    let grund = match alle(ids) {
        Ok(()) => return ids.iter().map(|id| (id.clone(), Ergebnis::Fertig)).collect(),
        Err(e) => format!("{e:#}"),
    };
    if ids.len() == 1 {
        return vec![(ids[0].clone(), Ergebnis::Fehlgeschlagen(grund))];
    }
    ids.iter()
        .map(|id| {
            let e = match eins(std::slice::from_ref(id)) {
                Ok(()) => Ergebnis::Fertig,
                Err(e) => Ergebnis::Fehlgeschlagen(format!("{e:#}")),
            };
            (id.clone(), e)
        })
        .collect()
}

/// Bestätigen (Rechteteil): Der Rechteteil installiert nur, was er mit einer eigenen, frischen Suche (`fund`)
/// selbst gefunden hat. `wunsch` kommt vom Aufrufer (Fenster, Tray) und gilt nur, soweit er mit dem Fund
/// übereinstimmt (Quelle und Kennung) und nichts ausgeschlossen ist; die Reihenfolge des Wunsches bleibt.
/// `None` (sudo, Timer): alles Gefundene, abzüglich der Ausschlüsse.
pub fn bestaetigen(wunsch: Option<&[Schluessel]>, fund: &Fund, ausschluesse: &Ausschluesse) -> Auswahl {
    let gefunden = |k: &Schluessel| fund.updates.iter().any(|u| u.quelle == k.quelle && u.id == k.id);
    let erlaubt = |k: &Schluessel| !ausschluesse.enthaelt(&k.id);
    let schluessel = |u: &Update| Schluessel {
        quelle: u.quelle,
        id: u.id.clone(),
    };
    Auswahl(match wunsch {
        Some(w) => w.iter().filter(|k| gefunden(k) && erlaubt(k)).cloned().collect(),
        None => fund.updates.iter().map(schluessel).filter(erlaubt).collect(),
    })
}

/// Alle Quellen nacheinander durchsuchen; Ausgeschlossenes fehlt im Fund.
pub fn suchen(quellen: &[&dyn Quelle], ausschluesse: &Ausschluesse) -> Fund {
    let mut fund = Fund::default();
    for q in quellen {
        match q.suchen() {
            Ok(updates) => fund
                .updates
                .extend(updates.into_iter().filter(|u| !ausschluesse.enthaelt(&u.id))),
            Err(e) => fund.fehler.push((q.name(), format!("{e:#}"))),
        }
    }
    fund
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{bail, Result};

    use std::cell::RefCell;

    struct TestQuelle(QuellenName, Option<&'static [&'static str]>, RefCell<Vec<Vec<String>>>);

    fn quelle(name: QuellenName, ids: Option<&'static [&'static str]>) -> TestQuelle {
        TestQuelle(name, ids, RefCell::default())
    }

    impl Quelle for TestQuelle {
        fn name(&self) -> QuellenName {
            self.0
        }
        fn suchen(&self) -> Result<Vec<Update>> {
            let Some(ids) = self.1 else { bail!("Netz weg") };
            Ok(ids.iter().map(|id| update(self.0, id)).collect())
        }
        fn installieren(&self, ids: &[String]) -> Vec<(String, Ergebnis)> {
            self.2.borrow_mut().push(ids.to_vec());
            ids.iter()
                .map(|id| {
                    let e = if id == "kaputt" {
                        Ergebnis::Fehlgeschlagen("Paket kaputt".into())
                    } else {
                        Ergebnis::Fertig
                    };
                    (id.clone(), e)
                })
                .collect()
        }
    }

    fn s(quelle: QuellenName, id: &str) -> Schluessel {
        Schluessel { quelle, id: id.into() }
    }

    fn fund(updates: &[(QuellenName, &str)]) -> Fund {
        Fund {
            updates: updates.iter().map(|(q, id)| update(*q, id)).collect(),
            fehler: Vec::new(),
        }
    }

    #[test]
    fn rechteteil_installiert_nur_was_die_frische_suche_bestaetigt() {
        let fund = fund(&[(QuellenName::Apt, "bash"), (QuellenName::Snap, "vlc")]);
        let wunsch = [
            s(QuellenName::Apt, "bash"),
            s(QuellenName::Apt, "erfunden"),
            s(QuellenName::Snap, "vlc"),
        ];
        let auswahl = bestaetigen(Some(&wunsch), &fund, &Ausschluesse(&[]));
        assert_eq!(
            auswahl.0,
            vec![s(QuellenName::Apt, "bash"), s(QuellenName::Snap, "vlc")]
        );
    }

    #[test]
    fn dieselbe_kennung_in_anderer_quelle_zaehlt_nicht() {
        // "firefox" steht nur als apt-Update an; als Snap angefragt wird es nicht installiert.
        let fund = fund(&[(QuellenName::Apt, "firefox")]);
        let wunsch = [s(QuellenName::Snap, "firefox")];
        assert!(bestaetigen(Some(&wunsch), &fund, &Ausschluesse(&[])).0.is_empty());
    }

    #[test]
    fn ausgeschlossenes_wird_nie_bestaetigt_auch_nicht_ungefragt() {
        // Der Fund enthält das Ausgeschlossene hier absichtlich (zweite Sicherung neben `suchen`).
        let fund = fund(&[(QuellenName::Apt, "firefox"), (QuellenName::Apt, "bash")]);
        let ausgeschlossen = ["Firefox".to_string()];
        let wunsch = [s(QuellenName::Apt, "firefox"), s(QuellenName::Apt, "bash")];
        let mit_wunsch = bestaetigen(Some(&wunsch), &fund, &Ausschluesse(&ausgeschlossen));
        assert_eq!(mit_wunsch.0, vec![s(QuellenName::Apt, "bash")]);
        let ohne_wunsch = bestaetigen(None, &fund, &Ausschluesse(&ausgeschlossen));
        assert_eq!(ohne_wunsch.0, vec![s(QuellenName::Apt, "bash")]);
    }

    #[test]
    fn ohne_wunsch_wird_alles_gefundene_installiert() {
        let fund = fund(&[(QuellenName::Apt, "a"), (QuellenName::Flatpak, "b.c.D")]);
        let auswahl = bestaetigen(None, &fund, &Ausschluesse(&[]));
        assert_eq!(
            auswahl.0,
            vec![s(QuellenName::Apt, "a"), s(QuellenName::Flatpak, "b.c.D")]
        );
        // Ein leerer Wunsch ist kein "alles": dann wird nichts installiert.
        assert!(bestaetigen(Some(&[]), &fund, &Ausschluesse(&[])).0.is_empty());
    }

    #[test]
    fn reihenfolge_des_wunsches_bleibt() {
        let fund = fund(&[
            (QuellenName::Apt, "a"),
            (QuellenName::Apt, "b"),
            (QuellenName::Apt, "c"),
        ]);
        let wunsch = [s(QuellenName::Apt, "c"), s(QuellenName::Apt, "a")];
        let auswahl = bestaetigen(Some(&wunsch), &fund, &Ausschluesse(&[]));
        assert_eq!(auswahl.0, vec![s(QuellenName::Apt, "c"), s(QuellenName::Apt, "a")]);
    }

    #[test]
    fn kennungen_werden_genau_verglichen() {
        // Groß-/Kleinschreibung ist bei der Bestätigung nicht egal (nur bei Ausschlüssen).
        let fund = fund(&[(QuellenName::Apt, "bash")]);
        let wunsch = [s(QuellenName::Apt, "BASH"), s(QuellenName::Apt, "bash ")];
        assert!(bestaetigen(Some(&wunsch), &fund, &Ausschluesse(&[])).0.is_empty());
    }

    fn update(quelle: QuellenName, id: &str) -> Update {
        Update {
            quelle,
            id: id.into(),
            name: id.into(),
            von: "1".into(),
            auf: "2".into(),
        }
    }

    #[test]
    fn fehler_einer_quelle_stoppt_die_anderen_nicht() {
        let kaputt = quelle(QuellenName::Apt, None);
        let gut = quelle(QuellenName::Apt, Some(&["firefox"]));
        let fund = suchen(&[&kaputt, &gut], &Ausschluesse(&[]));
        assert_eq!(fund.updates, [update(QuellenName::Apt, "firefox")]);
        assert_eq!(fund.fehler, [(QuellenName::Apt, "Netz weg".to_string())]);
    }

    #[test]
    fn ausgeschlossenes_fehlt_im_fund() {
        let q = quelle(QuellenName::Apt, Some(&["bash", "curl"]));
        let aus = ["BASH".to_string()];
        let fund = suchen(&[&q], &Ausschluesse(&aus));
        assert_eq!(fund.updates, [update(QuellenName::Apt, "curl")]);
    }

    fn schluessel(quelle: QuellenName, id: &str) -> Schluessel {
        Schluessel { quelle, id: id.into() }
    }

    #[test]
    fn jede_quelle_bekommt_nur_ihre_kennungen() {
        let apt = quelle(QuellenName::Apt, Some(&[]));
        let snap = quelle(QuellenName::Snap, Some(&[]));
        let flatpak = quelle(QuellenName::Flatpak, Some(&[]));
        let auswahl = Auswahl(vec![
            schluessel(QuellenName::Snap, "firefox"),
            schluessel(QuellenName::Apt, "bash"),
            schluessel(QuellenName::Apt, "kaputt"),
        ]);
        let bericht = installieren(&[&apt, &snap, &flatpak], &auswahl, &|_| {});
        assert_eq!(apt.2.take(), [vec!["bash".to_string(), "kaputt".to_string()]]);
        assert_eq!(snap.2.take(), [vec!["firefox".to_string()]]);
        assert!(flatpak.2.take().is_empty(), "Quelle ohne Auswahl wird nicht aufgerufen");
        let fertig = bericht.0.iter().filter(|(_, e)| *e == Ergebnis::Fertig).count();
        assert_eq!((fertig, bericht.0.len() - fertig), (2, 1));
        assert_eq!(
            bericht.0[2],
            (schluessel(QuellenName::Snap, "firefox"), Ergebnis::Fertig)
        );
    }

    #[test]
    fn meldet_beginn_und_ende_je_quelle() {
        let apt = quelle(QuellenName::Apt, Some(&[]));
        let auswahl = Auswahl(vec![schluessel(QuellenName::Apt, "bash")]);
        let gemeldet = RefCell::new(Vec::new());
        installieren(&[&apt], &auswahl, &|e| {
            gemeldet.borrow_mut().push(match e {
                Ereignis::Beginn(q, ids) => format!("Beginn {} {}", q.anzeige(), ids.join(",")),
                Ereignis::Ende(q, erg) => format!("Ende {} {}", q.anzeige(), erg.len()),
            })
        });
        assert_eq!(gemeldet.take(), ["Beginn apt bash", "Ende apt 1"]);
    }

    #[test]
    fn kaputtes_update_haelt_die_anderen_nicht_auf() {
        let namen = || vec!["gut".to_string(), "kaputt".to_string(), "auch-gut".to_string()];
        let schlaegt_fehl = |n: &[String]| {
            if n.iter().any(|x| x == "kaputt") {
                bail!("Paket kaputt")
            }
            Ok(())
        };
        let r = erst_zusammen_dann_einzeln(&namen(), &schlaegt_fehl, &schlaegt_fehl);
        assert_eq!(
            r,
            [
                ("gut".to_string(), Ergebnis::Fertig),
                ("kaputt".to_string(), Ergebnis::Fehlgeschlagen("Paket kaputt".into())),
                ("auch-gut".to_string(), Ergebnis::Fertig),
            ]
        );

        // Klappt alles zusammen, gibt es keine Einzelversuche.
        let r = erst_zusammen_dann_einzeln(&namen(), &|_| Ok(()), &|_| bail!("darf nicht laufen"));
        assert!(r.iter().all(|(_, e)| *e == Ergebnis::Fertig) && r.len() == 3);

        // Ein einzelnes Update wird nicht doppelt versucht.
        let r = erst_zusammen_dann_einzeln(&["x".to_string()], &|_| bail!("nein"), &|_| Ok(()));
        assert_eq!(r, [("x".to_string(), Ergebnis::Fehlgeschlagen("nein".into()))]);
    }
}
