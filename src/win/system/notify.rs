//! Windows-Benachrichtigungen (Toasts) – z. B. "3 Updates verfügbar", wenn der Agent im Tray läuft.
//!
//! Damit als Absender "Update-Agent" (mit eigenem Symbol) erscheint, wird beim ersten Mal
//! eine App-ID im Benutzerbereich der Registry registriert:
//! `HKCU\Software\Classes\AppUserModelId\UpdateAgent` mit Anzeigename und Symbol (PNG).
//! Dafür sind keine Adminrechte nötig. Das Senden selbst läuft über die Windows-Runtime-API
//! in PowerShell.

use crate::win::daten::store::{self, Config};
use crate::win::system::ps;
use std::sync::Once;

pub const APP_ID: &str = "UpdateAgent";
pub const APP_ID_KEY: &str = r"HKCU\Software\Classes\AppUserModelId\UpdateAgent";

/// Registriert Anzeigename und Symbol (einmal pro Programmstart).
fn ensure_registered() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = crate::win::system::sys::reg_set_sz(APP_ID_KEY, "DisplayName", "Update-Agent");
        if let Some(dir) = store::log_path().parent() {
            let icon = dir.join("icon.png");
            let png = crate::kern::icon::png_rgba(64, 64, &crate::kern::icon::rgba(64, false));
            if store::write_file(&icon, png).is_ok() {
                let _ = crate::win::system::sys::reg_set_sz(APP_ID_KEY, "IconUri", &icon.display().to_string());
            }
        }
    });
}

/// Zeigt eine Benachrichtigung, sofern sie nicht in den Einstellungen abgeschaltet ist.
/// Fehler werden ignoriert – eine fehlende Benachrichtigung darf nie etwas blockieren.
pub fn toast(title: &str, body: &str) {
    if Config::load().is_ok_and(|c| c.disable_notifications) {
        return;
    }
    ensure_registered();
    let _ = ps::run(&script(title, body));
}

/// Testbenachrichtigung – wird auch angezeigt, wenn Benachrichtigungen abgeschaltet sind,
/// und meldet Fehler (anders als `toast`).
pub fn test() -> anyhow::Result<()> {
    ensure_registered();
    ps::run(&script(
        "Test",
        "So sehen Benachrichtigungen aus, z. B. „3 Updates verfügbar“.",
    ))
    .map(|_| ())
}

/// Absender-ID von Windows PowerShell – immer vorhanden, braucht keine eigene Registrierung.
pub const POWERSHELL_APP_ID: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

fn script(title: &str, body: &str) -> String {
    script_for(APP_ID, title, body)
}

/// Skript für die Meldung nach der Deinstallation: ohne eigene App-ID, damit nichts neu registriert wird.
fn farewell_script(title: &str, body: &str) -> String {
    script_for(POWERSHELL_APP_ID, title, body)
}

/// Meldung nach der Deinstallation – registriert NICHTS (sonst blieben Registry-Eintrag und Symbol zurück).
pub fn farewell(title: &str, body: &str) {
    let _ = ps::run(&farewell_script(title, body));
}

fn script_for(app_id: &str, title: &str, body: &str) -> String {
    let xml = format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        xml_escape(title),
        xml_escape(body)
    );
    // Einfache Anführungszeichen für den PowerShell-String verdoppeln.
    let xml = xml.replace('\'', "''");
    format!(
        r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('{xml}')
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{app_id}').Show([Windows.UI.Notifications.ToastNotification]::new($xml))
"#
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_text_for_xml_and_powershell() {
        let s = script("3 Updates <neu>", "Tom's & Jerry's \"PC\"");
        assert!(s.contains("3 Updates &lt;neu&gt;"));
        assert!(s.contains("Tom&apos;s &amp; Jerry&apos;s &quot;PC&quot;"));
        // Im LoadXml('...')-Aufruf darf kein einzelnes ' das Literal beenden.
        let inner = s.split("LoadXml('").nth(1).unwrap().split("')").next().unwrap();
        assert!(!inner.contains('\''));
        assert!(s.contains("CreateToastNotifier('UpdateAgent')"));
    }

    #[test]
    fn farewell_toast_uses_no_own_registration() {
        // Nach der Deinstallation darf keine App-ID mehr registriert werden – Absender ist PowerShell.
        let s = farewell_script("Update-Agent deinstalliert", "Konfiguration und Log wurden behalten.");
        assert!(s.contains(&format!("CreateToastNotifier('{POWERSHELL_APP_ID}')")));
        assert!(!s.contains("CreateToastNotifier('UpdateAgent')"));
    }
}
