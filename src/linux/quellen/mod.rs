//! Woher Updates kommen.

pub mod apt;
pub mod flatpak;
pub mod snap;

use crate::kern::update::{QuellenName, Update};
use crate::linux::Pkg;

/// Die Pakete einer Quelle als Updates des gemeinsamen Kerns.
fn als_updates(quelle: QuellenName, pakete: Vec<Pkg>) -> Vec<Update> {
    pakete
        .into_iter()
        .map(|p| Update {
            quelle,
            id: p.id,
            name: p.name,
            von: p.from,
            auf: p.to,
        })
        .collect()
}
