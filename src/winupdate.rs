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
$d = $s.CreateUpdateDownloader(); $d.Updates = $coll; [void]$d.Download()
$i = $s.CreateUpdateInstaller();  $i.Updates = $coll; $res = $i.Install()
$results = @(for ($n = 0; $n -lt $coll.Count; $n++) {{
    [pscustomobject]@{{ title = $coll.Item($n).Title; code = [int]$res.GetUpdateResult($n).ResultCode }}
}})
ConvertTo-Json -InputObject @{{ results = $results; reboot_required = [bool]$res.RebootRequired }} -Compress -Depth 4
"#
    );
    let json = ps::run_timeout(&script, INSTALL_TIMEOUT).context("Windows-Update-Installation fehlgeschlagen")?;
    serde_json::from_str(&json).with_context(|| format!("Unerwartete Ausgabe: {json}"))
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
