//! Windows-Benachrichtigungen (Toasts) – z. B. "3 Updates verfügbar", wenn der Agent im Tray läuft.
//!
//! Damit als Absender "Update-Agent" (mit eigenem Symbol) erscheint, wird beim ersten Mal
//! eine App-ID im Benutzerbereich der Registry registriert:
//! `HKCU\Software\Classes\AppUserModelId\UpdateAgent` mit Anzeigename und Symbol (PNG).
//! Dafür sind keine Adminrechte nötig. Das Senden selbst läuft über die Windows-Runtime-API
//! in PowerShell.

use crate::ps;
use crate::store::{self, Config};
use std::sync::Once;

pub const APP_ID: &str = "UpdateAgent";
pub const APP_ID_KEY: &str = r"HKCU\Software\Classes\AppUserModelId\UpdateAgent";

/// Registriert Anzeigename und Symbol (einmal pro Programmstart).
fn ensure_registered() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = crate::sys::reg_set_sz(APP_ID_KEY, "DisplayName", "Update-Agent");
        if let Some(dir) = store::log_path().parent() {
            let icon = dir.join("icon.png");
            let _ = std::fs::create_dir_all(dir);
            let png = png_rgba(64, 64, &crate::gui::icon_rgba(64, false));
            if std::fs::write(&icon, png).is_ok() {
                let _ = crate::sys::reg_set_sz(APP_ID_KEY, "IconUri", &icon.display().to_string());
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
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{APP_ID}').Show([Windows.UI.Notifications.ToastNotification]::new($xml))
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

// ---------------------------------------------------------------------------
// Minimaler PNG-Encoder (RGBA, unkomprimiert) – für das Benachrichtigungs-Symbol.
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// RGBA-Pixel (Zeile für Zeile) als PNG-Datei.
pub fn png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    // Rohdaten: pro Zeile ein Filter-Byte (0 = keiner) + Pixel
    let mut raw = Vec::with_capacity((height * (width * 4 + 1)) as usize);
    for row in rgba.chunks((width * 4) as usize).take(height as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    // zlib mit "stored"-Blöcken (keine Kompression nötig)
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 Bit, RGBA, Standard-Kompression/Filter, kein Interlace

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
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
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn png_has_valid_structure() {
        let png = png_rgba(2, 2, &[255; 16]);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.ends_with(&[0xAE, 0x42, 0x60, 0x82])); // CRC von IEND
    }
}
