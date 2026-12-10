//! Windows-Benachrichtigungen (Toasts) – z. B. "3 Updates verfügbar", wenn der Agent im Tray läuft.
//!
//! Eine unverpackte EXE darf ohne registrierte App-ID keine eigenen Toasts senden.
//! Deshalb läuft die Benachrichtigung über die App-ID von Windows PowerShell
//! (als Absender erscheint daher "Windows PowerShell").

use crate::ps;
use crate::store::Config;

/// Zeigt eine Benachrichtigung, sofern sie nicht in den Einstellungen abgeschaltet ist.
/// Fehler werden ignoriert – eine fehlende Benachrichtigung darf nie etwas blockieren.
pub fn toast(title: &str, body: &str) {
    if Config::load().is_ok_and(|c| c.disable_notifications) {
        return;
    }
    let _ = ps::run(&script(title, body));
}

/// Testbenachrichtigung – wird auch angezeigt, wenn Benachrichtigungen abgeschaltet sind,
/// und meldet Fehler (anders als `toast`).
pub fn test() -> anyhow::Result<()> {
    ps::run(&script(
        "Update-Agent: Test",
        "So sehen Benachrichtigungen aus, z. B. „3 Updates verfügbar“.",
    ))
    .map(|_| ())
}

fn script(title: &str, body: &str) -> String {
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
$app = '{{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($app).Show([Windows.UI.Notifications.ToastNotification]::new($xml))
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
        assert!(s.contains("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}"));
    }
}
