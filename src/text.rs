//! Kleine Helfer für verständliche Texte in Oberfläche, Tray und Benachrichtigungen.

/// „1 Update“, „3 Updates“ – statt „3 Update(s)“.
pub fn count(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// Hinweis, solange Windows nach Administratorrechten fragt (UAC-Abfrage).
pub fn confirm_uac(what: &str) -> String {
    format!("Bitte bei der Windows-Abfrage auf „Ja“ klicken – {what} …")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_with_real_plural() {
        assert_eq!(count(0, "Update"), "0 Updates");
        assert_eq!(count(1, "Update"), "1 Update");
        assert_eq!(count(3, "Programm-Update"), "3 Programm-Updates");
    }
}
