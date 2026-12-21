//! Programme, die nie aktualisiert werden sollen.

/// Kennungen der ausgeschlossenen Programme; Groß-/Kleinschreibung ist egal.
pub struct Ausschluesse<'a>(pub &'a [String]);

impl Ausschluesse<'_> {
    pub fn enthaelt(&self, id: &str) -> bool {
        self.0.iter().any(|e| e.eq_ignore_ascii_case(id))
    }
}
