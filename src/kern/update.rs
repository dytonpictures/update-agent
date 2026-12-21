//! Ein Update und die Quelle, aus der es kommt (siehe `GLOSSARY.md`).

/// Ein Weg, über den Updates gefunden werden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuellenName {
    Apt,
    Snap,
    Flatpak,
    FlatpakBenutzer,
}

impl QuellenName {
    /// Name, wie er in Meldungen und im Log steht.
    pub fn anzeige(self) -> &'static str {
        match self {
            QuellenName::Apt => "apt",
            QuellenName::Snap => "Snap",
            QuellenName::Flatpak => "Flatpak",
            QuellenName::FlatpakBenutzer => "Flatpak (Benutzer)",
        }
    }
}

/// Eine verfügbare neue Version aus genau einer Quelle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub quelle: QuellenName,
    pub id: String,
    pub name: String,
    pub von: String,
    pub auf: String,
}

/// Ein Update eindeutig: Quelle plus Kennung. Ausschlüsse wirken weiter nur über die Kennung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schluessel {
    pub quelle: QuellenName,
    pub id: String,
}
