//! Systemwiederherstellungspunkt vor Updates mit Adminrechten.
//!
//! Ein Fehlschlag blockiert nie ein Update – das Ergebnis landet nur im Log.

use crate::win::daten::store::Config;
use crate::win::system::ps;
use crate::win::system::sys;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Created,
    /// Windows legt standardmäßig höchstens einen Punkt pro 24 Stunden an.
    Skipped,
    Failed(String),
}

/// Ausgabe des Skripts aus [`create`] auswerten.
pub fn parse_result(stdout: &str) -> Outcome {
    match stdout.trim() {
        "CREATED" => Outcome::Created,
        "SKIPPED" => Outcome::Skipped,
        other => Outcome::Failed(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Legt einen Wiederherstellungspunkt an (Adminrechte nötig).
pub fn create(description: &str) -> Outcome {
    let script = format!(
        "Checkpoint-Computer -Description '{}' -RestorePointType MODIFY_SETTINGS \
         -WarningVariable w -WarningAction SilentlyContinue; if ($w) {{ 'SKIPPED' }} else {{ 'CREATED' }}",
        description.replace('\'', "''")
    );
    match ps::run_timeout(&script, 10 * sys::MINUTE) {
        Ok(out) => parse_result(&out),
        Err(e) => Outcome::Failed(format!("{e:#}")),
    }
}

/// Vor einem Lauf mit Adminrechten: Punkt anlegen (falls nicht abgeschaltet).
/// Gibt die Meldung für Log/Verlauf zurück; `None`, wenn abgeschaltet.
pub fn before_updates(cfg: &Config) -> Option<String> {
    if cfg.disable_restore_point {
        return None;
    }
    Some(match create("Update-Agent: vor Updates") {
        Outcome::Created => "Wiederherstellungspunkt angelegt.".to_string(),
        Outcome::Skipped => {
            "Wiederherstellungspunkt übersprungen (Windows legt höchstens einen pro 24 Stunden an).".to_string()
        }
        Outcome::Failed(e) => format!("Wiederherstellungspunkt nicht möglich: {e} – Updates laufen trotzdem."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_restore_results() {
        assert_eq!(parse_result("CREATED"), Outcome::Created);
        assert_eq!(parse_result("SKIPPED\r\n"), Outcome::Skipped);
        assert!(matches!(parse_result(""), Outcome::Failed(_)));
    }
}
