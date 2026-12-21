//! Microsoft 365 / Office (Click-to-Run).
//!
//! - Installierte Version und Update-Kanal stehen in der Registry.
//! - Die neueste Version pro Kanal liefert Microsofts offizieller Release-Feed.
//! - Aktualisiert wird mit Microsofts eigenem `OfficeC2RClient.exe`. Der stößt das Update
//!   nur an; der Click-to-Run-Dienst lädt und installiert im Hintergrund. Deshalb wartet
//!   der Agent danach, bis die neue Version wirklich installiert ist.

use crate::win::quellen::apps::{self, compare_versions, Source, Upgrade};
use crate::win::system::ps;
use crate::win::system::sys;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

pub const ID: &str = "Microsoft.Office";

const CONFIG_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Office\ClickToRun\Configuration";
const FEED_URL: &str = "https://clients.config.office.net/releases/v1.0/OfficeReleases";

/// Wie lange auf das fertige Update gewartet wird (Download + Installation).
const WAIT_TIMEOUT: Duration = Duration::from_secs(90 * 60);
const POLL_INTERVAL: Duration = Duration::from_secs(20);

pub struct Installed {
    pub version: String,
    channel_url: String,
}

/// Ist Office Click-to-Run installiert? Dann Version und Kanal.
pub fn installed() -> Option<Installed> {
    let version = sys::reg_value(CONFIG_KEY, "VersionToReport")?;
    let channel_url =
        sys::reg_value(CONFIG_KEY, "UpdateChannel").or_else(|| sys::reg_value(CONFIG_KEY, "CDNBaseUrl"))?;
    Some(Installed { version, channel_url })
}

/// Microsofts Update-Werkzeug (fester Pfad unter "Common Files").
fn client_exe() -> Option<PathBuf> {
    let p = sys::program_files().join(r"Common Files\microsoft shared\ClickToRun\OfficeC2RClient.exe");
    p.exists().then_some(p)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    channel: String,
    latest_version: String,
    office_versions: Vec<OfficeVersion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfficeVersion {
    legacy_version: String,
    cdn_base_url: String,
}

fn fetch_feed() -> Result<Vec<Channel>> {
    let script = format!("(Invoke-WebRequest -UseBasicParsing -Uri '{FEED_URL}' -TimeoutSec 60).Content");
    let json = ps::run_timeout(&script, 2 * sys::MINUTE).context("Office-Release-Feed nicht erreichbar")?;
    serde_json::from_str(&json).context("Office-Release-Feed hat ein unerwartetes Format")
}

/// Letzter Pfadteil der Kanal-URL = Kanal-GUID.
fn guid(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn channel_for<'a>(feed: &'a [Channel], channel_url: &str) -> Option<&'a Channel> {
    let g = guid(channel_url);
    feed.iter()
        .find(|c| c.office_versions.iter().any(|v| guid(&v.cdn_base_url) == g))
}

fn channel_name(feed_name: &str) -> &str {
    match feed_name {
        "Monthly" => "Current Channel",
        "MonthlyPreview" => "Current Channel (Preview)",
        "Beta" => "Beta Channel",
        "MonthlyEnterprise" => "Monthly Enterprise Channel",
        "SemiAnnual" => "Semi-Annual Enterprise Channel",
        "SemiAnnualPreview" => "Semi-Annual Enterprise Channel (Preview)",
        other => other,
    }
}

/// Prüft auf ein Office-Update. `Ok(None)` = kein Office oder aktuell.
pub fn check() -> Result<Option<Upgrade>> {
    let Some(inst) = installed() else {
        return Ok(None);
    };
    if client_exe().is_none() {
        return Ok(None);
    }
    let feed = fetch_feed()?;
    let Some(ch) = channel_for(&feed, &inst.channel_url) else {
        bail!("Office-Update-Kanal unbekannt ({})", inst.channel_url);
    };
    if compare_versions(&ch.latest_version, &inst.version) != Ordering::Greater {
        return Ok(None);
    }
    Ok(Some(Upgrade {
        name: format!("Microsoft 365 / Office – {}", channel_name(&ch.channel)),
        id: ID.to_string(),
        version: inst.version,
        available: ch.latest_version.clone(),
        source: Source::Office,
    }))
}

/// Alle Versionen des installierten Kanals (für Versionswahl/Downgrade).
pub fn list_versions() -> Result<Vec<String>> {
    let inst = installed().context("Office (Click-to-Run) ist nicht installiert")?;
    let feed = fetch_feed()?;
    let ch = channel_for(&feed, &inst.channel_url).context("Office-Update-Kanal unbekannt")?;
    Ok(ch.office_versions.iter().map(|v| v.legacy_version.clone()).collect())
}

/// Aktualisiert Office auf `to`. Mit `exact = true` genau diese Version (auch Downgrade),
/// sonst die neueste des Kanals. Wartet, bis die Version installiert ist.
pub fn update(to: &str, exact: bool, quiet: bool) -> Result<apps::Installed> {
    let exe = client_exe().context("OfficeC2RClient.exe nicht gefunden")?;

    // Office fragt selbst nach, falls Programme geöffnet sind – nichts wird hart geschlossen.
    let mut args = vec![
        "/update".to_string(),
        "user".to_string(),
        "displaylevel=false".to_string(),
        "forceappshutdown=false".to_string(),
        "updatepromptuser=true".to_string(),
    ];
    if exact {
        args.push(format!("updatetoversion={to}"));
    }
    let mut cmd = Command::new(exe);
    cmd.args(&args);
    // Ob der Client sofort zurückkehrt oder bis zum Ende wartet, ist nicht dokumentiert –
    // daher dasselbe großzügige Zeitlimit wie für das Warten danach.
    let out = sys::output(&mut cmd, WAIT_TIMEOUT, "OfficeC2RClient")?;
    if !out.status.success() {
        bail!(
            "Office-Update konnte nicht gestartet werden (Code {:?})",
            out.status.code()
        );
    }
    if !quiet {
        println!("   Office-Update gestartet – warte auf Abschluss (bis zu 90 Minuten) …");
    }

    let reached = |current: &str| {
        let ord = compare_versions(current, to);
        if exact {
            ord == Ordering::Equal
        } else {
            ord != Ordering::Less
        }
    };
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        std::thread::sleep(POLL_INTERVAL);
        if let Some(inst) = installed() {
            if reached(&inst.version) {
                return Ok(apps::Installed::Done);
            }
        }
        if Instant::now() >= deadline {
            bail!(
                "Office-Update nach 90 Minuten nicht abgeschlossen – läuft evtl. noch im Hintergrund \
                 oder wartet darauf, dass Office-Programme geschlossen werden"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"[
      {"channel":"Monthly","channelId":"Current","latestVersion":"16.0.20625.20206",
       "officeVersions":[
         {"legacyVersion":"16.0.20625.20206","cdnBaseUrl":"http://officecdn.microsoft.com/pr/492350f6-3a01-4f97-b9c0-c7c6ddf67d60"},
         {"legacyVersion":"16.0.20625.20174","cdnBaseUrl":"http://officecdn.microsoft.com/pr/492350f6-3a01-4f97-b9c0-c7c6ddf67d60"}]},
      {"channel":"Beta","channelId":"BetaChannel","latestVersion":"16.0.20808.20006",
       "officeVersions":[
         {"legacyVersion":"16.0.20808.20006","cdnBaseUrl":"http://officecdn.microsoft.com/pr/5440fd1f-7ecb-4221-8110-145efaa6372f"}]}
    ]"#;

    #[test]
    fn finds_channel_by_cdn_guid() {
        let feed: Vec<Channel> = serde_json::from_str(FEED).unwrap();
        let ch = channel_for(
            &feed,
            "http://officecdn.microsoft.com/pr/492350F6-3A01-4F97-B9C0-C7C6DDF67D60",
        )
        .unwrap();
        assert_eq!(ch.channel, "Monthly");
        assert_eq!(ch.latest_version, "16.0.20625.20206");
        assert_eq!(channel_name(&ch.channel), "Current Channel");
        assert!(channel_for(&feed, "http://example.com/pr/unbekannt").is_none());
    }
}
