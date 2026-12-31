//! Windows-Updates über die Windows-Update-COM-API (Microsoft.Update.Session).

use crate::win::system::ps;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Alle nicht installierten, nicht ausgeblendeten Updates – auch Treiber. Was davon optional ist
/// (Treiber, „BrowseOnly“ wie Vorschau-Updates), installiert der Agent nur, wenn es angehakt ist (#9).
const CRITERIA: &str = "IsInstalled=0 and IsHidden=0";

/// PowerShell-Ausdruck: Ist `$u` ein optionales Update (Windows zeigt es unter „Optionale Updates“)?
const PS_OPTIONAL: &str = "($u.BrowseOnly -or $u.Type -eq 2)";

/// Die Suche dauert meist Sekunden, bei langsamer Verbindung auch mal länger.
const SEARCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20 * 60);
/// Große kumulative Updates brauchen inkl. Download teils sehr lange.
const INSTALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4 * 60 * 60);

#[derive(Debug, Clone, Deserialize)]
pub struct WinUpdate {
    pub title: String,
    pub kb: String,
    /// UpdateID (GUID) – damit der Admin-Teil genau die angehakten optionalen Updates installiert.
    #[serde(default)]
    pub id: String,
    /// Optional (Treiber oder „BrowseOnly“): nie vorausgewählt, nie automatisch installiert.
    #[serde(default)]
    pub optional: bool,
}

/// Welche Windows-Updates installiert werden sollen.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct WinChoice {
    /// Alle normalen (nicht optionalen) Updates.
    pub regular: bool,
    /// Angehakte optionale Updates (UpdateIDs).
    pub optional_ids: Vec<String>,
}

impl WinChoice {
    /// Nur die normalen Updates – so arbeiten geplanter Task und `update`.
    pub fn regular() -> Self {
        Self {
            regular: true,
            optional_ids: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.regular && self.optional_ids.is_empty()
    }

    /// Wie viele Einträge der Liste `ups` diese Wahl betrifft.
    pub fn count(&self, ups: &[WinUpdate]) -> usize {
        ups.iter()
            .filter(|u| {
                if u.optional {
                    self.optional_ids.contains(&u.id)
                } else {
                    self.regular
                }
            })
            .count()
    }
}

/// Ist `s` eine UpdateID (GUID `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`)? Nur solche kommen ins Skript.
pub fn is_update_id(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// PowerShell-Liste `@('id1','id2')` – nur aus geprüften UpdateIDs (keine Anführungszeichen möglich).
fn ps_id_list(ids: &[String]) -> Result<String> {
    if let Some(bad) = ids.iter().find(|id| !is_update_id(id)) {
        anyhow::bail!("Ungültige Update-ID: {bad}");
    }
    let quoted: Vec<String> = ids.iter().map(|id| format!("'{id}'")).collect();
    Ok(format!("@({})", quoted.join(",")))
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
    let script = search_script();
    let json = ps::run_timeout(&script, SEARCH_TIMEOUT).context("Windows-Update-Suche fehlgeschlagen")?;
    serde_json::from_str(&json).with_context(|| format!("Unerwartete Ausgabe: {json}"))
}

/// WUA liefert die letzte Änderung der Veröffentlichung in UTC. Bei unbekannter
/// Klassifizierung oder fehlendem Datum nichts aufschieben. Der Kategoriename
/// ist sprachabhängig, die GUID der „Security Updates“ dagegen überall gleich.
/// Beide Gruppen behalten die Reihenfolge der Suche bei.
fn priorisierte_suche(tage: u16) -> String {
    format!(
        r#"
$s = New-Object -ComObject Microsoft.Update.Session
$r = $s.CreateUpdateSearcher().Search("{CRITERIA}")
$tage = {tage}
$stichtag = [DateTime]::UtcNow.AddDays(-$tage)
$sicherheit = New-Object System.Collections.ArrayList
$weitere = New-Object System.Collections.ArrayList
foreach ($u in $r.Updates) {{
    $schutz = $false
    $bekannt = $false
    try {{
        foreach ($k in $u.Categories) {{
            if ($k.CategoryID -eq '0fa1201d-4330-4fa8-8ae9-b877473b6441') {{
                $schutz = $true
                break
            }}
            if ($k.Type -eq 'UpdateClassification' -and $k.CategoryID) {{ $bekannt = $true }}
        }}
    }} catch {{ $bekannt = $false }}
    if ($schutz) {{
        [void]$sicherheit.Add($u)
        continue
    }}
    if ($tage -gt 0 -and $bekannt) {{
        $datum = $null
        try {{ $datum = $u.LastDeploymentChangeTime }} catch {{ }}
        if ($datum -is [DateTime] -and $datum -gt $stichtag) {{ continue }}
    }}
    [void]$weitere.Add($u)
}}
$updates = $sicherheit.ToArray() + $weitere.ToArray()
"#
    )
}

fn search_script() -> String {
    let suche = priorisierte_suche(0);
    format!(
        r#"
{suche}
$list = @(foreach ($u in $updates) {{
    if ($u.InstallationBehavior.CanRequestUserInput) {{ continue }}
    [pscustomobject]@{{
        title    = $u.Title
        kb       = (@($u.KBArticleIDs) | ForEach-Object {{ "KB$_" }}) -join ','
        id       = $u.Identity.UpdateID
        optional = [bool]{PS_OPTIONAL}
    }}
}})
ConvertTo-Json -InputObject $list -Compress
"#
    )
}

/// Lädt alle normalen (nicht optionalen) Windows-Updates herunter und installiert sie (Adminrechte nötig).
/// Für manuelle Läufe ohne Wartezeit.
pub fn install_all() -> Result<InstallSummary> {
    install(&WinChoice::regular())
}

/// Installiert die gewählten Windows-Updates (Adminrechte nötig). Es wird frisch gesucht; optionale
/// Updates nur, wenn ihre ID angehakt ist.
pub fn install(choice: &WinChoice) -> Result<InstallSummary> {
    ausfuehren(choice, 0)
}

/// Nur geplante Läufe dürfen reguläre Updates ohne Sicherheitsbezug zurückstellen.
pub fn install_geplant(tage: u16) -> Result<InstallSummary> {
    ausfuehren(&WinChoice::regular(), tage)
}

fn ausfuehren(choice: &WinChoice, tage: u16) -> Result<InstallSummary> {
    let script = install_script(choice, tage)?;
    let json = ps::run_timeout(&script, INSTALL_TIMEOUT).context("Windows-Update-Installation fehlgeschlagen")?;
    serde_json::from_str(&json).with_context(|| format!("Unerwartete Ausgabe: {json}"))
}

fn install_script(choice: &WinChoice, tage: u16) -> Result<String> {
    let suche = priorisierte_suche(tage);
    let want = ps_id_list(&choice.optional_ids)?;
    let regular = if choice.regular { "$true" } else { "$false" };
    let script = format!(
        r#"
$want = {want}
$regular = {regular}
{suche}
$coll = New-Object -ComObject Microsoft.Update.UpdateColl
foreach ($u in $updates) {{
    # Updates mit Benutzereingabe würden unbeaufsichtigt ewig warten -> überspringen.
    if ($u.InstallationBehavior.CanRequestUserInput) {{ continue }}
    if ({PS_OPTIONAL}) {{
        if ($want -notcontains $u.Identity.UpdateID) {{ continue }}
    }} elseif (-not $regular) {{ continue }}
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
    Ok(script)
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
        0x8007_0BC9 => "Bitte erst neu starten, dann erneut versuchen",
        0x8024_402C | 0x8007_2EE2 | 0x8007_2EFD | 0x8007_2EE7 => "Keine Verbindung zum Update-Server",
        0x8024_0016 => "Es läuft schon eine andere Installation, oder der PC muss erst neu starten",
        0x8024_0017 => "Das Update wird auf diesem PC nicht (mehr) gebraucht",
        0x8024_200B => "Die Installation des Updates ist fehlgeschlagen",
        0x800F_081F => "Wichtige Windows-Dateien fehlen oder sind beschädigt",
        0x800F_0922 => "Installation abgebrochen – oft fehlt Speicherplatz oder die Internetverbindung",
        _ => return Some(format!("Unbekannter Fehler (Code 0x{code:08X})")),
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
    fn accepts_only_update_ids() {
        assert!(is_update_id("8a6a4f4e-1c2b-4d5e-9f00-0123456789ab"));
        assert!(!is_update_id("8a6a4f4e-1c2b-4d5e-9f00-0123456789a"));
        assert!(!is_update_id("8a6a4f4e-1c2b-4d5e-9f00-0123456789ag"));
        assert!(!is_update_id("'); Remove-Item C:\\ -Recurse; ('"));
        assert!(!is_update_id(""));
        assert_eq!(ps_id_list(&[]).unwrap(), "@()");
        let id = "8a6a4f4e-1c2b-4d5e-9f00-0123456789ab".to_string();
        assert_eq!(ps_id_list(std::slice::from_ref(&id)).unwrap(), format!("@('{id}')"));
        assert!(ps_id_list(&["x'y".into()]).is_err());
    }

    #[test]
    fn install_script_filters_optional_updates() {
        let id = "8a6a4f4e-1c2b-4d5e-9f00-0123456789ab";
        let task = install_script(&WinChoice::regular(), 0).unwrap();
        assert!(task.contains("$want = @()") && task.contains("$regular = $true"));
        let picked = install_script(
            &WinChoice {
                regular: false,
                optional_ids: vec![id.into()],
            },
            0,
        )
        .unwrap();
        assert!(picked.contains(&format!("$want = @('{id}')")) && picked.contains("$regular = $false"));
        assert!(install_script(
            &WinChoice {
                regular: true,
                optional_ids: vec!["x'; Remove-Item".into()],
            },
            0
        )
        .is_err());
        assert!(search_script().contains("optional = [bool]($u.BrowseOnly -or $u.Type -eq 2)"));
    }

    #[test]
    fn sicherheitsupdates_kommen_vor_der_wartefrist() {
        let manuell = install_script(&WinChoice::regular(), 0).unwrap();
        let geplant = install_script(&WinChoice::regular(), 7).unwrap();
        for skript in [search_script(), manuell] {
            assert!(skript.contains("$tage = 0"));
            assert!(skript.contains("$updates = $sicherheit.ToArray() + $weitere.ToArray()"));
            assert!(skript.contains("foreach ($u in $updates)"));
        }
        assert!(geplant.contains("$tage = 7"));
        assert!(geplant.contains("$k.CategoryID -eq '0fa1201d-4330-4fa8-8ae9-b877473b6441'"));
        assert!(geplant.find("$sicherheit.Add($u)").unwrap() < geplant.find("$u.LastDeploymentChangeTime").unwrap());
        assert!(geplant.contains("if ($tage -gt 0 -and $bekannt)"));
        assert!(geplant.contains("$datum -is [DateTime] -and $datum -gt $stichtag"));
        assert!(geplant.contains("$want = @()") && geplant.contains("$want -notcontains $u.Identity.UpdateID"));
    }

    #[test]
    fn choice_counts_regular_and_picked_optional() {
        let u = |id: &str, optional| WinUpdate {
            title: id.into(),
            kb: String::new(),
            id: id.into(),
            optional,
        };
        let ups = [u("a", false), u("b", false), u("c", true), u("d", true)];
        assert_eq!(WinChoice::regular().count(&ups), 2);
        let c = WinChoice {
            regular: false,
            optional_ids: vec!["d".into()],
        };
        assert_eq!(c.count(&ups), 1);
        assert!(!c.is_empty());
        assert!(WinChoice::default().is_empty());
        // Ältere Suchergebnisse ohne id/optional gelten als normale Updates.
        let old: WinUpdate = serde_json::from_str(r#"{"title":"T","kb":"KB1"}"#).unwrap();
        assert!(!old.optional);
    }

    #[test]
    fn explains_windows_update_errors() {
        assert_eq!(error_text(0), None);
        assert_eq!(
            error_text(0x8007_0070u32 as i32).as_deref(),
            Some("Zu wenig Speicherplatz auf dem Systemlaufwerk (0x80070070)")
        );
        assert_eq!(
            error_text(0x8024_FFFFu32 as i32).as_deref(),
            Some("Unbekannter Fehler (Code 0x8024FFFF)")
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
