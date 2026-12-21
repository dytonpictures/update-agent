//! Debug-Werkzeuge – nur im Debug-Build (`cargo build --features debug-tools`).
//!
//! Im normalen Build ist `ON` falsch: `trace` tut dann nichts, und die Texte werden gar nicht erst
//! gebaut (sie kommen als Closure). Der Debug-Build entsteht nur in GitHub Actions als Artefakt
//! (`.github/workflows/debug-build.yml`) und wird nie als Release oder per Selbst-Update verteilt.
//!
//! Protokoll: `%LOCALAPPDATA%\update-agent\update-agent-debug.log` (ab 5 MB nach `.log.1`) und die
//! letzten Zeilen im Speicher für das Diagnose-Fenster (F12).

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Ist dies ein Debug-Build?
pub const ON: bool = cfg!(feature = "debug-tools");

const RING_MAX: usize = 500;
const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;

static RING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static FRAMES: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
static WINDOW_OPEN: AtomicBool = AtomicBool::new(true);

fn started() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

pub fn log_path() -> PathBuf {
    crate::win::daten::store::log_path().with_file_name("update-agent-debug.log")
}

/// Eine Zeile ins Debug-Protokoll schreiben (nur im Debug-Build).
pub fn trace(msg: impl FnOnce() -> String) {
    if !ON {
        return;
    }
    let thread = std::thread::current();
    let line = format!(
        "[{} +{}ms] [{}] {}",
        crate::win::system::sys::local_now().stamp(),
        started().elapsed().as_millis(),
        thread.name().unwrap_or("?"),
        msg()
    );
    {
        let mut ring = RING.lock().unwrap_or_else(PoisonError::into_inner);
        if ring.len() >= RING_MAX {
            ring.pop_front();
        }
        ring.push_back(line.clone());
    }
    let path = log_path();
    if !crate::win::system::sys::safe_to_write(&path)
        || !crate::win::system::sys::safe_to_write(&path.with_extension("log.1"))
    {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Die letzten Zeilen des Debug-Protokolls.
pub fn lines() -> Vec<String> {
    RING.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .cloned()
        .collect()
}

/// Text auf höchstens `max` Zeichen kürzen (für Prozessausgaben im Protokoll).
pub fn clip(text: &str, max: usize) -> String {
    let text = text.trim_end();
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head} … (+{} Zeichen)", total - max)
}

/// Programm und Argumente lesbar, lange Argumente (z. B. kodierte PowerShell-Skripte) gekürzt.
pub fn command_text(cmd: &std::process::Command) -> String {
    let mut s = cmd.get_program().to_string_lossy().into_owned();
    for a in cmd.get_args() {
        s.push(' ');
        s.push_str(&clip(&a.to_string_lossy(), 120));
    }
    s
}

/// Ein gezeichnetes Bild zählen (für „Bilder pro Sekunde“).
pub fn frame() {
    if !ON {
        return;
    }
    let now = Instant::now();
    let mut f = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
    f.push_back(now);
    while f
        .front()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2))
    {
        f.pop_front();
    }
}

/// Bilder pro Sekunde über die letzten zwei Sekunden.
pub fn fps() -> f32 {
    let f = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let recent = f.iter().filter(|t| t.elapsed() <= Duration::from_secs(2)).count();
    recent as f32 / 2.0
}

/// Diagnose-Fenster (F12 blendet es ein und aus). `state` ist eine Zusammenfassung des Zustands.
pub fn window(ctx: &eframe::egui::Context, state: &str) {
    use eframe::egui;
    if !ON {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::F12)) {
        WINDOW_OPEN.fetch_xor(true, Ordering::Relaxed);
    }
    let mut open = WINDOW_OPEN.load(Ordering::Relaxed);
    egui::Window::new("Diagnose (Debug-Build, F12)")
        .open(&mut open)
        .default_width(560.0)
        .default_height(420.0)
        .show(ctx, |ui| {
            ui.label(format!(
                "Bilder pro Sekunde: {:.1}   ·   läuft seit {} s",
                fps(),
                started().elapsed().as_secs()
            ));
            ui.label(format!("Debug-Log: {}", log_path().display()));
            ui.separator();
            ui.label(egui::RichText::new(state).monospace().small());
            ui.separator();
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                for l in lines() {
                    ui.label(egui::RichText::new(l).monospace().small());
                }
            });
        });
    WINDOW_OPEN.store(open, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_long_text() {
        assert_eq!(clip("kurz\r\n", 10), "kurz");
        assert_eq!(clip("äöüäöü", 3), "äöü … (+3 Zeichen)");
    }

    #[test]
    fn shows_command_with_short_args() {
        let mut c = std::process::Command::new("C:\\x\\tool.exe");
        c.args(["-a", &"y".repeat(200)]);
        let t = command_text(&c);
        assert!(t.starts_with("C:\\x\\tool.exe -a yyyy"), "{t}");
        assert!(t.ends_with("(+80 Zeichen)"), "{t}");
    }
}
