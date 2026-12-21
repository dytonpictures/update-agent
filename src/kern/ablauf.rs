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

impl Bericht {
    pub fn fertig(&self) -> usize {
        self.0.iter().filter(|(_, e)| *e == Ergebnis::Fertig).count()
    }

    pub fn fehlgeschlagen(&self) -> usize {
        self.0.len() - self.fertig()
    }
}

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
        assert_eq!(bericht.fertig(), 2);
        assert_eq!(bericht.fehlgeschlagen(), 1);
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
