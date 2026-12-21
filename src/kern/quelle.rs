//! Die Schnittstelle, die jede Quelle erfüllt.

use super::update::{QuellenName, Update};
use anyhow::Result;

pub trait Quelle {
    fn name(&self) -> QuellenName;
    /// Verfügbare Updates, ohne Rücksicht auf Ausschlüsse (die wendet der Ablauf an).
    fn suchen(&self) -> Result<Vec<Update>>;
}
