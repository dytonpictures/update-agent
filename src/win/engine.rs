//! Gemeinsame Quellenwahl und Paketaufträge für CLI, Tray und Fenster.
use super::daten::store::Config;
use super::quellen::{apps, office, winupdate};
use anyhow::{bail, Result};
#[derive(clap::Args, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scope {
    /// Nur Programme (winget und – falls installiert – Chocolatey)
    #[arg(long, conflicts_with = "windows")]
    pub apps: bool,
    /// Nur Windows Update
    #[arg(long)]
    pub windows: bool,
}

impl Scope {
    pub fn apps(self) -> bool {
        self.apps || !self.windows
    }
    pub fn windows(self) -> bool {
        self.windows || !self.apps
    }
}

/// Paket-Beschreibung für gezielte Befehle (installierte Version ist hier egal).
pub fn package(id: &str, choco: bool) -> apps::Upgrade {
    let is_office = id.eq_ignore_ascii_case("office") || id.eq_ignore_ascii_case(office::ID);
    let source = if is_office {
        apps::Source::Office
    } else if choco {
        apps::Source::Choco
    } else {
        apps::Source::Winget
    };
    apps::Upgrade {
        name: id.to_string(),
        id: if is_office {
            office::ID.to_string()
        } else {
            id.to_string()
        },
        version: String::new(),
        available: String::new(),
        source,
    }
}

impl Scope {
    pub fn programme(self, cfg: &Config) -> apps::Found {
        if self.apps() {
            apps::find(cfg)
        } else {
            apps::Found::default()
        }
    }
    pub fn system(self) -> Result<Vec<winupdate::WinUpdate>> {
        if self.windows() {
            winupdate::search()
        } else {
            Ok(Vec::new())
        }
    }
    pub fn titel(self) -> &'static str {
        if self.apps {
            "Nur Programme"
        } else if self.windows {
            "Nur Windows"
        } else {
            "Alle Quellen"
        }
    }
}

pub fn pruefe_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 256
        || id.starts_with('-')
        || !id.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
    {
        bail!("Eine gültige Paket-ID eingeben, z. B. Mozilla.Firefox");
    }
    Ok(())
}

pub fn gesperrt(cfg: &Config, u: &apps::Upgrade) -> bool {
    cfg.is_excluded(&u.id) || cfg.automation.blockiert(&u.id, &u.available)
}

pub fn ausfuehren(u: &apps::Upgrade, ziel: Option<&str>, quiet: bool) -> Result<apps::Installed> {
    let version = ziel.unwrap_or(&u.available);
    let regeln = Config::load()?.automation;
    if regeln.blockiert(&u.id, version) {
        bail!("Diese Version ist gesperrt.");
    }
    match ziel {
        Some(v) if v != u.available || u.available.is_empty() => {
            if v.is_empty() || v.starts_with('-') || v.chars().any(char::is_control) {
                bail!("Ungültige Version");
            }
            apps::install_version(u, v, quiet)
        }
        _ => {
            let fest = regeln
                .versionen
                .iter()
                .any(|r| r.split_once('=').is_some_and(|(id, _)| id.eq_ignore_ascii_case(&u.id)));
            if fest && (version.is_empty() || version.starts_with('-') || version.contains('…')) {
                bail!("Zielversion nicht eindeutig");
            }
            apps::upgrade(u, quiet, fest.then_some(version))
        }
    }
}

pub fn inventar() -> Result<Vec<String>> {
    let text = super::system::ps::run_timeout(
        r#"
$pfade = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*')
Get-ItemProperty -Path $pfade -ErrorAction SilentlyContinue |
 Where-Object { $_.DisplayName -and $_.SystemComponent -ne 1 } |
 ForEach-Object { "$($_.DisplayName)  ·  $($_.DisplayVersion)  ·  $($_.Publisher)" } |
 Sort-Object -Unique
"#,
        std::time::Duration::from_secs(30),
    )?;
    Ok(text.lines().map(String::from).collect())
}

pub fn diagnose() -> Result<String> {
    use super::system::{ps, sys};
    let text = ps::run_timeout(
        r#"
$os=Get-CimInstance Win32_OperatingSystem
"$($os.Caption) · Build $($os.BuildNumber) · $($os.OSArchitecture)"
$d=[IO.DriveInfo]::new([IO.Path]::GetPathRoot([Environment]::SystemDirectory))
"Systemlaufwerk: $([math]::Round($d.AvailableFreeSpace/1GB,1)) GiB frei"
Get-Service wuauserv,bits,Schedule -ErrorAction SilentlyContinue | ForEach-Object {"$($_.DisplayName): $($_.Status)"}
"#,
        std::time::Duration::from_secs(25),
    )?;
    let quelle = |ok| if ok { "erkannt" } else { "nicht erkannt" };
    Ok(format!(
        "{text}\nWinGet: {}\nChocolatey: {}\nOffice: {}\nStrom: {}\nNeustart nötig: {}\nKonfiguration: {}",
        quelle(super::quellen::winget::exe().is_ok()),
        quelle(super::quellen::choco::exe().is_some()),
        quelle(office::installed().is_some()),
        if sys::on_battery() {
            "Akku / Energiesparen"
        } else {
            "Netzbetrieb"
        },
        if ps::reboot_pending() { "ja" } else { "nein" },
        Config::load().map_or_else(|e| e.to_string(), |_| "OK".into())
    ))
}

pub fn prozesse() -> Result<Vec<String>> {
    Ok(super::system::ps::run_timeout(
        "Get-Process | Select-Object -ExpandProperty ProcessName",
        std::time::Duration::from_secs(12),
    )?
    .lines()
    .map(|n| n.trim().to_ascii_lowercase())
    .collect())
}

pub fn aktiv(u: &apps::Upgrade, offen: &[String]) -> bool {
    let id = u.id.rsplit('.').next().unwrap_or(&u.id);
    offen.iter().any(|name| {
        name.eq_ignore_ascii_case(id)
            || name.eq_ignore_ascii_case(&u.name)
            || (u.source == apps::Source::Office
                && matches!(
                    name.as_str(),
                    "winword" | "excel" | "outlook" | "powerpnt" | "msaccess" | "onenote"
                ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bereiche_und_id() {
        let all = Scope::default();
        assert!(all.apps() && all.windows());
        assert!(!Scope { apps: true, ..all }.windows());
        assert!(!Scope { windows: true, ..all }.apps());
        for id in ["", "--help", "A B", "a=b", "a/b"] {
            assert!(pruefe_id(id).is_err());
        }
        assert!(pruefe_id("Mozilla.Firefox").is_ok());
    }
}
