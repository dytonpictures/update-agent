//! Windows-Updates über die Windows-Update-COM-API (Microsoft.Update.Session).

use crate::ps;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const CRITERIA: &str = "IsInstalled=0 and IsHidden=0 and Type='Software'";

/// Die Suche dauert meist Sekunden, bei langsamer Verbindung auch mal länger.
const SEARCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20 * 60);
/// Große kumulative Updates brauchen inkl. Download teils sehr lange.
const INSTALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4 * 60 * 60);

#[derive(Debug, Deserialize)]
pub struct WinUpdate {
    pub title: String,
    pub kb: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct InstallResult {
    pub title: String,
    /// 2 = erfolgreich, 3 = mit Fehlern, 4 = fehlgeschlagen, 5 = abgebrochen
    pub code: i32,
    /// Fehlercode von Windows Update (Installation, sonst Download); 0 = keiner
    #[serde(default)]
    pub hresult: i32,
}

impl InstallResult {
    /// Zeile für Verlauf, Log und Konsole: `[Ergebnis] Titel – Grund`.
    pub fn line(&self) -> String {
        let mut s = format!("[{}] {}", code_text(self.code), self.title);
        if self.code != 2 {
            if let Some(why) = error_text(self.hresult) {
                s.push_str(" – ");
                s.push_str(&why);
            }
        }
        s
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct InstallSummary {
    pub results: Vec<InstallResult>,
    pub reboot_required: bool,
}

/// Sucht nach verfügbaren Windows-Updates (benötigt keine Adminrechte).
pub fn search() -> Result<Vec<WinUpdate>> {
    let script = format!(
        r#"
$s = New-Object -ComObject Microsoft.Update.Session
$r = $s.CreateUpdateSearcher().Search("{CRITERIA}")
$list = @(foreach ($u in $r.Updates) {{
    if ($u.InstallationBehavior.CanRequestUserInput) {{ continue }}
    [pscustomobject]@{{
        title   = $u.Title
        kb      = (@($u.KBArticleIDs) | ForEach-Object {{ "KB$_" }}) -join ','
    }}
}})
ConvertTo-Json -InputObject $list -Compress
"#
    );
    let json = ps::run_timeout(&script, SEARCH_TIMEOUT).context("Windows-Update-Suche fehlgeschlagen")?;
    serde_json::from_str(&json).with_context(|| format!("Unerwartete Ausgabe: {json}"))
}

/// Lädt alle verfügbaren Windows-Updates herunter und installiert sie (Adminrechte nötig).
pub fn install_all() -> Result<InstallSummary> {
    let script = format!(
        r#"
$s = New-Object -ComObject Microsoft.Update.Session
$r = $s.CreateUpdateSearcher().Search("{CRITERIA}")
$coll = New-Object -ComObject Microsoft.Update.UpdateColl
foreach ($u in $r.Updates) {{
    # Updates mit Benutzereingabe würden unbeaufsichtigt ewig warten -> überspringen.
    if ($u.InstallationBehavior.CanRequestUserInput) {{ continue }}
    if (-not $u.EulaAccepted) {{ $u.AcceptEula() }}
    [void]$coll.Add($u)
}}
if ($coll.Count -eq 0) {{
    ConvertTo-Json -InputObject @{{ results = @(); reboot_required = $false }} -Compress
    return
}}
$d = $s.CreateUpdateDownloader(); $d.Updates = $coll; $dres = $d.Download()
$i = $s.CreateUpdateInstaller();  $i.Updates = $coll; $res = $i.Install()
$results = @(for ($n = 0; $n -lt $coll.Count; $n++) {{
    $ir = $res.GetUpdateResult($n)
    $hr = [int]$ir.HResult
    if ($hr -eq 0) {{ $hr = [int]$dres.GetUpdateResult($n).HResult }}
    [pscustomobject]@{{ title = $coll.Item($n).Title; code = [int]$ir.ResultCode; hresult = $hr }}
}})
ConvertTo-Json -InputObject @{{ results = $results; reboot_required = [bool]$res.RebootRequired }} -Compress -Depth 4
"#
    );
    let json = ps::run_timeout(&script, INSTALL_TIMEOUT).context("Windows-Update-Installation fehlgeschlagen")?;
    serde_json::from_str(&json).with_context(|| format!("Unerwartete Ausgabe: {json}"))
}

/// Lesbarer Grund zu einem Windows-Update-Fehlercode; `None` ohne Fehlercode.
pub fn error_text(hresult: i32) -> Option<String> {
    if hresult == 0 {
        return None;
    }
    let code = hresult as u32;
    let why = match code {
        0x8007_0070 => "Zu wenig Speicherplatz auf dem Systemlaufwerk",
        0x8007_0422 => "Der Windows-Update-Dienst ist deaktiviert",
        0x8007_0BC9 => "Erst neu starten, dann erneut versuchen",
        0x8024_402C | 0x8007_2EE2 | 0x8007_2EFD | 0x8007_2EE7 => "Keine Verbindung zum Update-Server",
        0x8024_0016 => "Gerade läuft schon eine andere Installation, oder ein Neustart steht aus",
        0x8024_0017 => "Das Update passt nicht (mehr) zu diesem PC",
        0x8024_200B => "Der Installer des Updates ist fehlgeschlagen",
        0x800F_081F => "Benötigte Systemdateien fehlen – „DISM /Online /Cleanup-Image /RestoreHealth“ hilft oft",
        0x800F_0922 => "Installation abgebrochen – oft zu wenig Platz auf der Systempartition oder keine Verbindung",
        _ => return Some(format!("Windows-Update-Fehlercode 0x{code:08X}")),
    };
    Some(format!("{why} (0x{code:08X})"))
}

pub fn code_text(code: i32) -> &'static str {
    match code {
        2 => "OK",
        3 => "mit Fehlern",
        4 => "FEHLGESCHLAGEN",
        5 => "abgebrochen",
        _ => "unbekannt",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_windows_update_errors() {
        assert_eq!(error_text(0), None);
        assert_eq!(
            error_text(0x8007_0070u32 as i32).as_deref(),
            Some("Zu wenig Speicherplatz auf dem Systemlaufwerk (0x80070070)")
        );
        assert_eq!(
            error_text(0x8024_FFFFu32 as i32).as_deref(),
            Some("Windows-Update-Fehlercode 0x8024FFFF")
        );
    }

    #[test]
    fn line_shows_reason_only_on_failure() {
        let r = |code, hresult| InstallResult {
            title: "KB1".into(),
            code,
            hresult,
        };
        assert_eq!(r(2, 0).line(), "[OK] KB1");
        assert_eq!(r(4, 0).line(), "[FEHLGESCHLAGEN] KB1");
        assert_eq!(
            r(4, 0x8007_0422u32 as i32).line(),
            "[FEHLGESCHLAGEN] KB1 – Der Windows-Update-Dienst ist deaktiviert (0x80070422)"
        );
        // Ältere Berichte ohne Fehlercode lassen sich weiter lesen.
        let old: InstallResult = serde_json::from_str(r#"{"title":"KB2","code":2}"#).unwrap();
        assert_eq!(old.hresult, 0);
    }
}
