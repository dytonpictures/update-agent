//! Geplanter Task über die Windows-Aufgabenplanung (schtasks).

use crate::win::system::ps::CREATE_NO_WINDOW;
use crate::win::system::sys;
use anyhow::{bail, Context, Result};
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

/// Aufgabendefinition: läuft auch im Akkubetrieb, holt einen verpassten Termin nach (PC war aus),
/// startet nie doppelt und wird spätestens nach 12 Stunden beendet.
fn task_xml(exe: &str, time: &str, day: Option<&str>) -> Result<String> {
    crate::win::cli::validate_time(time)?;
    let schedule = match day {
        None => "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string(),
        Some(d) => {
            let name = match d.to_ascii_uppercase().as_str() {
                "MON" => "Monday",
                "TUE" => "Tuesday",
                "WED" => "Wednesday",
                "THU" => "Thursday",
                "FRI" => "Friday",
                "SAT" => "Saturday",
                "SUN" => "Sunday",
                _ => bail!("Unbekannter Tag '{d}' (erlaubt: MON, TUE, WED, THU, FRI, SAT, SUN)"),
            };
            format!(
                "<ScheduleByWeek><DaysOfWeek><{name} /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>"
            )
        }
    };
    let exe = xml_escape(exe);
    let time = xml_escape(time);
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Update-Agent: installiert Updates automatisch</Description></RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2025-01-01T{time}:00</StartBoundary>
      <Enabled>true</Enabled>
      {schedule}
    </CalendarTrigger>
  </Triggers>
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

pub fn show() -> Result<String> {
    schtasks(&["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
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
}
