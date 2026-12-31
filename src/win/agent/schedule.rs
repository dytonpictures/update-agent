//! Geplanter Task über die Windows-Aufgabenplanung (schtasks).

use crate::win::system::ps::CREATE_NO_WINDOW;
use crate::win::system::{ps, sys};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const TASK_NAME: &str = "UpdateAgent";

fn schtasks(args: &[&str]) -> Result<String> {
    let mut cmd = Command::new(sys::system_tool("schtasks.exe"));
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    let out = sys::output(&mut cmd, sys::MINUTE, "schtasks")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!(
            "schtasks ist fehlgeschlagen (als Administrator ausführen?): {}",
            err.trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Legt einen täglichen (oder wöchentlichen, wenn `day` gesetzt ist) Task an.
///
/// Sicherheit: Der Task läuft mit höchsten Rechten. Läge die EXE in einem Ordner,
/// den der normale Benutzer beschreiben darf, könnte jedes Programm sie austauschen
/// und bekäme beim nächsten Lauf Adminrechte. Deshalb nur von einem geschützten Ort.
pub fn create(time: &str, day: Option<&str>) -> Result<()> {
    create_for(&std::env::current_exe()?, time, day)
}

/// Wie [`create`], aber für eine bestimmte EXE (z. B. die gerade installierte).
pub fn create_for(exe: &std::path::Path, time: &str, day: Option<&str>) -> Result<()> {
    if !sys::exe_is_protected(exe) {
        bail!(
            "Aus Sicherheitsgründen nur aus einem geschützten Ordner möglich.\n\
             Bitte den Agenten zuerst installieren ('update-agent install-self' oder im Fenster\n\
             „Auf diesem PC installieren“) und danach von dort starten: {}",
            sys::installed_exe().display()
        );
    }
    let xml = task_xml(&exe.display().to_string(), time, day)?;
    // Die Datei liegt im geschützten Programmordner: Aus einem benutzerbeschreibbaren Ort (Temp) könnte
    // ein anderes Programm sie zwischen Schreiben und Einlesen austauschen – und bekäme einen Task mit Adminrechten.
    let file = sys::install_dir().join("task.xml");
    let _ = std::fs::remove_file(&file);
    // schtasks erwartet UTF-16 (mit BOM).
    let bytes: Vec<u8> = std::iter::once(0xFEFF)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&file, bytes).with_context(|| format!("{} konnte nicht geschrieben werden", file.display()))?;
    let path = file.display().to_string();
    let result = schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &path, "/F"]).map(|_| ());
    let _ = std::fs::remove_file(&file);
    result
}

const TAGE: [(&str, &str, &str); 7] = [
    ("MON", "Monday", "Montag"),
    ("TUE", "Tuesday", "Dienstag"),
    ("WED", "Wednesday", "Mittwoch"),
    ("THU", "Thursday", "Donnerstag"),
    ("FRI", "Friday", "Freitag"),
    ("SAT", "Saturday", "Samstag"),
    ("SUN", "Sunday", "Sonntag"),
];

/// Windows unterstützt höchstens 48 Auslöser pro Aufgabe.
pub fn validate_times(zeiten: &str) -> Result<()> {
    let mut gesehen = Vec::new();
    for zeit in zeiten.split(',') {
        crate::win::cli::validate_time(zeit)?;
        if gesehen.contains(&zeit) {
            bail!("Die Uhrzeit {zeit} ist doppelt angegeben.");
        }
        if gesehen.len() >= 48 {
            bail!("Windows erlaubt höchstens 48 Uhrzeiten.");
        }
        gesehen.push(zeit);
    }
    Ok(())
}

/// Aufgabendefinition: läuft auch im Akkubetrieb, holt einen verpassten Termin nach (PC war aus),
/// startet nie doppelt und wird spätestens nach 12 Stunden beendet.
fn task_xml(exe: &str, time: &str, day: Option<&str>) -> Result<String> {
    validate_times(time)?;
    let schedule = match day {
        None => "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string(),
        Some(d) => {
            let Some((_, name, _)) = TAGE.iter().find(|(code, _, _)| d.eq_ignore_ascii_case(code)) else {
                bail!("Unbekannter Tag '{d}' (erlaubt: MON, TUE, WED, THU, FRI, SAT, SUN)");
            };
            format!(
                "<ScheduleByWeek><DaysOfWeek><{name} /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>"
            )
        }
    };
    let exe = xml_escape(exe);
    let mut ausloeser = String::new();
    for zeit in time.split(',') {
        ausloeser.push_str(&format!(
            "    <CalendarTrigger>
      <StartBoundary>2025-01-01T{zeit}:00</StartBoundary>
      <Enabled>true</Enabled>
      {schedule}
    </CalendarTrigger>
"
        ));
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Update-Agent: installiert Updates automatisch</Description></RegistrationInfo>
  <Triggers>
{ausloeser}  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT12H</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>update --yes --quiet</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    ))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn remove() -> Result<()> {
    schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]).map(|_| ())
}

/// Ist der geplante Task eingerichtet?
pub fn exists() -> bool {
    schtasks(&["/Query", "/TN", TASK_NAME]).is_ok()
}

#[derive(Clone, Debug)]
pub struct Zeitplan {
    /// Leer bei einer außerhalb des Agenten eingerichteten, abweichenden Wiederholung.
    pub zeiten: String,
    pub tag: Option<&'static str>,
    pub aktiv: bool,
    pub naechster: Option<String>,
    pub letzter: Option<String>,
    pub ergebnis: Option<i64>,
    pub verpasst: u32,
}

impl std::fmt::Display for Zeitplan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let status = if self.aktiv { "Aktiv" } else { "Deaktiviert" };
        if self.zeiten.is_empty() {
            writeln!(f, "{status} · Eigener Zeitplan in der Windows-Aufgabenplanung")?;
        } else {
            let tag = TAGE
                .iter()
                .find(|(code, _, _)| Some(*code) == self.tag)
                .map_or("Täglich", |t| t.2);
            writeln!(f, "{status} · {tag} um {} Uhr", self.zeiten.replace(',', ", "))?;
        }
        writeln!(
            f,
            "Nächster Start: {}",
            self.naechster.as_deref().unwrap_or("nicht geplant")
        )?;
        write!(f, "Letzter Start: {}", self.letzter.as_deref().unwrap_or("noch nie"))?;
        match self.ergebnis {
            Some(0) => write!(f, " (erfolgreich)")?,
            Some(1) => write!(f, " (einzelne Updates fehlgeschlagen)")?,
            Some(0x41301) => write!(f, " (läuft noch)")?,
            Some(code) => write!(f, " (Fehlercode {code})")?,
            None => (),
        }
        write!(f, "\nVerpasste Starts: {}", self.verpasst)
    }
}

#[derive(Deserialize)]
struct Termin {
    tag: String,
    start: String,
}

impl Termin {
    fn lesen(&self) -> Option<(Option<&'static str>, &str)> {
        let tag = match self.tag.as_str() {
            "taeglich" => None,
            name => Some(TAGE.iter().find(|(_, xml, _)| *xml == name)?.0),
        };
        let (_, zeit) = self.start.split_once('T')?;
        let zeit = zeit.strip_suffix(":00")?;
        crate::win::cli::validate_time(zeit).ok()?;
        Some((tag, zeit))
    }
}

/// Nur einheitliche Tages- oder Wochenpläne lassen sich im Agenten bearbeiten.
fn wiederholung(termine: &[Termin]) -> Option<(Option<&'static str>, String)> {
    let (tag, _) = termine.first()?.lesen()?;
    let mut zeiten = Vec::new();
    for termin in termine {
        let (anderer_tag, zeit) = termin.lesen()?;
        if anderer_tag != tag {
            return None;
        }
        zeiten.push(zeit);
    }
    zeiten.sort_unstable();
    let zeiten = zeiten.join(",");
    validate_times(&zeiten).ok()?;
    Some((tag, zeiten))
}

fn auswerten(json: &str) -> Result<Option<Zeitplan>> {
    #[derive(Deserialize)]
    struct Aufgabe {
        termine: Vec<Termin>,
        aktiv: bool,
        naechster: Option<String>,
        letzter: Option<String>,
        ergebnis: i64,
        verpasst: u32,
    }

    let Some(aufgabe) =
        serde_json::from_str::<Option<Aufgabe>>(json).context("Ungültige Antwort der Aufgabenplanung")?
    else {
        return Ok(None);
    };
    let (tag, zeiten) = wiederholung(&aufgabe.termine).unwrap_or_default();
    // SCHED_S_TASK_HAS_NOT_RUN ist kein fehlgeschlagener Lauf.
    let letzter = aufgabe.letzter.filter(|_| aufgabe.ergebnis != 0x41303);
    Ok(Some(Zeitplan {
        tag,
        zeiten,
        aktiv: aufgabe.aktiv,
        naechster: aufgabe.naechster.filter(|_| aufgabe.aktiv),
        ergebnis: letzter.as_ref().map(|_| aufgabe.ergebnis),
        letzter,
        verpasst: aufgabe.verpasst,
    }))
}

/// Fragt den aktuellen Stand ab. Nur eine fehlende Aufgabe ergibt Ok(None).
pub fn read() -> Result<Option<Zeitplan>> {
    auswerten(&ps::run_timeout(include_str!("zeitplan.ps1"), sys::MINUTE)?)
}

pub fn show() -> Result<String> {
    Ok(match read()? {
        Some(plan) => format!("{plan}\n"),
        None => "Automatische Updates sind nicht eingerichtet.\n".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_xml_runs_on_battery_and_catches_up() {
        let x = task_xml(r"C:\Program Files\UpdateAgent\update-agent.exe", "03:00", None).unwrap();
        assert!(x.contains("<StartBoundary>2025-01-01T03:00:00</StartBoundary>"));
        assert!(x.contains("<DaysInterval>1</DaysInterval>"));
        assert!(x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(x.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(x.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(x.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(x.contains(r"<Command>C:\Program Files\UpdateAgent\update-agent.exe</Command>"));
        assert!(x.contains("<Arguments>update --yes --quiet</Arguments>"));
    }

    #[test]
    fn task_xml_weekly_and_escaping() {
        let x = task_xml(r"C:\A&B\a.exe", "22:30", Some("sun")).unwrap();
        assert!(x.contains("<Sunday />"));
        assert!(x.contains("<WeeksInterval>1</WeeksInterval>"));
        assert!(x.contains(r"<Command>C:\A&amp;B\a.exe</Command>"));
        assert!(task_xml("x", "03:00", Some("XYZ")).is_err());
        assert!(task_xml("x", "+3:00", None).is_err());
        assert!(task_xml("x", "3:00", None).is_err());
    }

    #[test]
    fn mehrere_zeiten_eine_aufgabe() {
        let xml = task_xml("agent.exe", "00:00,08:15,23:59", Some("wed")).unwrap();
        assert_eq!(xml.matches("<CalendarTrigger>").count(), 3);
        assert_eq!(xml.matches("<Wednesday />").count(), 3);
        assert_eq!(xml.matches("<Exec>").count(), 1);
        assert!(xml.contains("T08:15:00</StartBoundary>"));
        for falsch in ["", "08:00,", "08:00,08:00", "08:00,24:01", "08:00,<Exec/>"] {
            assert!(task_xml("x", falsch, None).is_err());
        }
        let zeiten = (0..48).map(|i| format!("01:{i:02}")).collect::<Vec<_>>().join(",");
        assert!(validate_times(&zeiten).is_ok());
        assert!(validate_times(&format!("{zeiten},01:48")).is_err());
    }

    #[test]
    fn wochentag_zeiten_und_laufdaten() {
        let plan = auswerten(
            r#"{
            "termine":[{"tag":"Sunday","start":"2025-01-01T22:00:00"},
                       {"tag":"Sunday","start":"2025-01-01T06:10:00"}],
            "aktiv":true,"naechster":"12.01.2025 06:10","letzter":"05.01.2025 22:00",
            "ergebnis":1,"verpasst":2
        }"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan.tag, Some("SUN"));
        assert_eq!(plan.zeiten, "06:10,22:00");
        assert_eq!(plan.naechster.as_deref(), Some("12.01.2025 06:10"));
        assert_eq!(plan.letzter.as_deref(), Some("05.01.2025 22:00"));
        assert_eq!(plan.ergebnis, Some(1));
        assert_eq!(plan.verpasst, 2);
        assert!(plan.to_string().contains("Sonntag um 06:10, 22:00 Uhr"));
    }

    #[test]
    fn deaktiviert_und_noch_nie_gelaufen() {
        let plan = auswerten(
            r#"{
            "termine":[{"tag":"taeglich","start":"2025-01-01T08:00:00"}],
            "aktiv":false,"naechster":null,"letzter":null,"ergebnis":267011,"verpasst":0
        }"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan.tag, None);
        assert_eq!(plan.zeiten, "08:00");
        assert!(!plan.aktiv);
        assert_eq!(plan.ergebnis, None);
        assert!(plan.to_string().contains("noch nie"));
    }

    #[test]
    fn abweichender_plan_ist_weder_fehlend_noch_taeglich() {
        let plan = auswerten(
            r#"{
            "termine":[{"tag":"Tuesday","start":"2025-01-01T04:30:00"},
                       {"tag":"Thursday","start":"2025-01-01T06:10:00"}],
            "aktiv":true,"ergebnis":0,"verpasst":0
        }"#,
        )
        .unwrap()
        .unwrap();
        assert!(plan.zeiten.is_empty());
        assert!(!plan.to_string().contains("Täglich"));
        assert!(auswerten("null").unwrap().is_none());
        assert!(auswerten("Zugriff verweigert").is_err());
    }
}
