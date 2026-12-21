//! Der gemeinsame Ablauf über alle Quellen.

use super::ausschluss::Ausschluesse;
use super::quelle::Quelle;
use super::update::{QuellenName, Update};

/// Alles, was eine Suche ergeben hat.
#[derive(Debug, Default)]
pub struct Fund {
    pub updates: Vec<Update>,
    /// Fehler einzelner Quellen (die anderen wurden trotzdem gesucht).
    pub fehler: Vec<(QuellenName, String)>,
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

    struct TestQuelle(QuellenName, Option<&'static [&'static str]>);

    impl Quelle for TestQuelle {
        fn name(&self) -> QuellenName {
            self.0
        }
        fn suchen(&self) -> Result<Vec<Update>> {
            let Some(ids) = self.1 else { bail!("Netz weg") };
            Ok(ids.iter().map(|id| update(self.0, id)).collect())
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
        let kaputt = TestQuelle(QuellenName::Apt, None);
        let gut = TestQuelle(QuellenName::Snap, Some(&["firefox"]));
        let fund = suchen(&[&kaputt, &gut], &Ausschluesse(&[]));
        assert_eq!(fund.updates, [update(QuellenName::Snap, "firefox")]);
        assert_eq!(fund.fehler, [(QuellenName::Apt, "Netz weg".to_string())]);
    }

    #[test]
    fn ausgeschlossenes_fehlt_im_fund() {
        let quelle = TestQuelle(QuellenName::Apt, Some(&["bash", "curl"]));
        let aus = ["BASH".to_string()];
        let fund = suchen(&[&quelle], &Ausschluesse(&aus));
        assert_eq!(fund.updates, [update(QuellenName::Apt, "curl")]);
    }
}
