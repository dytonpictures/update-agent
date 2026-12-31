//! Benutzereinstellungen dürfen geplante Installationen nur weiter einschränken.
use super::system::{ps, sys};
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Regeln {
    pub nur_netz: bool,
    pub akku_min: u8,
    pub frei_gb: u16,
    pub inaktiv_min: u16,
    pub ungetaktet: bool,
    pub vollbild_pause: bool,
    pub laufende: bool,
    pub wiederholen: bool,
    pub warte_tage: u16,
    pub versionen: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Status {
    frei: Option<u64>,
    getaktet: Option<bool>,
    praesentation: bool,
    inaktiv: u32,
}

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(state: *mut i32) -> i32;
}
#[repr(C)]
struct Eingabe {
    size: u32,
    tick: u32,
}
#[link(name = "user32")]
extern "system" {
    fn GetLastInputInfo(info: *mut Eingabe) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

impl Regeln {
    pub fn blockiert(&self, id: &str, version: &str) -> bool {
        self.versionen.iter().any(|regel| {
            regel
                .split_once('=')
                .is_some_and(|(paket, ziel)| paket.eq_ignore_ascii_case(id) && ziel == version)
        })
    }

    fn grund(&self, st: &Status, akku: bool, prozent: Option<u8>) -> Option<String> {
        let grund = if self.nur_netz && akku {
            "Akkubetrieb"
        } else if akku && self.akku_min > 0 && prozent.is_none_or(|p| p < self.akku_min) {
            "Akkustand zu niedrig oder unbekannt"
        } else if self.vollbild_pause && st.praesentation {
            "Vollbild, Spiel oder Präsentation"
        } else if st.inaktiv < u32::from(self.inaktiv_min) {
            "Rechner wird verwendet"
        } else if self.frei_gb > 0 && st.frei.is_none_or(|v| v < u64::from(self.frei_gb)) {
            "Zu wenig freier Speicher oder Speicher unbekannt"
        } else if self.ungetaktet && st.getaktet != Some(false) {
            "Getaktete oder unbekannte Verbindung"
        } else {
            return None;
        };
        Some(grund.into())
    }

    pub fn pause(&self) -> Result<Option<String>> {
        let mut st = Status::default();
        if self.frei_gb > 0 || self.ungetaktet {
            st = serde_json::from_str(&ps::run_timeout(
                r#"
$metered = $null
try {
 $n=[Windows.Networking.Connectivity.NetworkInformation, Windows.Networking.Connectivity, ContentType=WindowsRuntime]::GetInternetConnectionProfile()
 if ($n) { $metered=$n.GetConnectionCost().NetworkCostType.ToString() -ne 'Unrestricted' }
} catch {}
$d=[IO.DriveInfo]::new([IO.Path]::GetPathRoot([Environment]::SystemDirectory))
@{frei=[int64][math]::Floor($d.AvailableFreeSpace/1GB);getaktet=$metered;praesentation=$false;inaktiv=0}|ConvertTo-Json -Compress
"#,
                std::time::Duration::from_secs(15),
            )?)?;
        }
        let mut info = Eingabe {
            size: std::mem::size_of::<Eingabe>() as u32,
            tick: 0,
        };
        let mut mode = 0;
        unsafe {
            if GetLastInputInfo(&mut info) != 0 {
                st.inaktiv = GetTickCount().wrapping_sub(info.tick) / 60000;
            }
            st.praesentation = SHQueryUserNotificationState(&mut mode) == 0 && matches!(mode, 2..=4 | 7);
        }
        Ok(self.grund(&st, sys::on_battery(), sys::akkustand()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn einschraenkungen() {
        let mut r = Regeln::default();
        let st = Status::default();
        assert_eq!(r.grund(&st, true, None), None);
        r.akku_min = 50;
        assert!(r.grund(&st, true, Some(49)).is_some());
        assert_eq!(r.grund(&st, true, Some(50)), None);
        r.ungetaktet = true;
        assert!(r.grund(&st, false, None).is_some());
        r.versionen.push("A.b=1.2".into());
        assert!(r.blockiert("a.B", "1.2"));
        assert!(!r.blockiert("A.b", "1.20"));
    }
}
