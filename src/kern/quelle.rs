//! Die Schnittstelle, die jede Quelle erfüllt.

use super::ablauf::Ergebnis;
use super::update::{QuellenName, Update};
use anyhow::Result;

pub trait Quelle {
    fn name(&self) -> QuellenName;
    /// Verfügbare Updates, ohne Rücksicht auf Ausschlüsse (die wendet der Ablauf an).
    fn suchen(&self) -> Result<Vec<Update>>;
    /// Genau diese Updates installieren (die Kennungen sind schon geprüft). Ein Update, das scheitert,
    /// hält die anderen nicht auf. Zu jeder Kennung kommt ein Ergebnis zurück.
    fn installieren(&self, ids: &[String]) -> Vec<(String, Ergebnis)>;
}
