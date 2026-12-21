//! Symbol im Infobereich (AppIndicator über GTK) – eigener, kleiner Prozess (`update-agent tray`).
//!
//! Wie unter Windows: sucht beim Start und dann alle 6 Stunden im Hintergrund (im Akkubetrieb ausgesetzt),
//! meldet neue Updates und kann alle Updates installieren oder das Fenster öffnen. Anders als unter Windows
//! ist das Fenster ein eigener Prozess – unter Wayland lässt sich ein Fenster nicht zuverlässig verstecken.

use crate::kern::text::count;
use crate::linux::agent::selfupdate;
use crate::linux::fenster::gui;
use crate::linux::install;
use crate::linux::log;
use crate::linux::search;
use crate::linux::system::proc;
use crate::linux::Config;
use crate::linux::Found;
use crate::linux::Request;
use anyhow::{Context, Result};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Wie oft im Hintergrund nach Updates gesucht wird.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Sperre: nur ein Tray-Symbol je Benutzer.
const TRAY_LOCK: &str = "tray.lock";
/// Datei, die das Fenster nach einer Installation berührt – dann sucht der Tray neu.
pub const CHANGED_STAMP: &str = "geaendert";

#[derive(Default)]
struct Status {
    busy: Option<String>,
    installing: bool,
    found: Option<Found>,
    last_search: Option<SystemTime>,
    /// Anzahl Updates bei der letzten Benachrichtigung (keine Wiederholungen).
    notified_total: usize,
    /// Menü muss neu beschriftet werden.
    changed: bool,
    /// Zuletzt gemeldete neue Version des Agenten (keine Wiederholungen).
    notified_agent: Option<String>,
    /// Das Programm wurde ersetzt – neu starten, sobald nichts mehr läuft.
    restart: bool,
}

type Shared = Arc<Mutex<Status>>;

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, Status> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ist die Hintergrundsuche fällig? `elapsed`: `None` = noch nie gesucht, `Some(None)` = Uhr wurde
/// zurückgestellt. Im Akkubetrieb nie – sie wird nachgeholt, sobald das Netzteil dran ist.
fn search_due(elapsed: Option<Option<Duration>>, on_battery: bool) -> bool {
    if on_battery {
        return false;
    }
    match elapsed {
        None | Some(None) => true,
        Some(Some(d)) => d >= CHECK_INTERVAL,
    }
}

/// Erste Zeile im Menü: was gerade los ist.
fn status_text(busy: Option<&str>, total: Option<usize>) -> String {
    match (busy, total) {
        (Some(b), _) => b.to_string(),
        (None, None) => "Noch nicht gesucht".into(),
        (None, Some(0)) => "Alles aktuell".into(),
        (None, Some(n)) => format!("{} verfügbar", count(n, "Update")),
    }
}

/// Text der Benachrichtigung nach einer Installation.
fn finished_text(done: usize, failed: usize, cancelled: bool, reboot: bool) -> String {
    let mut t = if cancelled && done == 0 {
        "Abgebrochen – es wurde nichts installiert.".to_string()
    } else if failed == 0 {
        format!("{} installiert.", count(done, "Update"))
    } else {
        format!(
            "{} installiert, {} nicht geklappt. Mehr dazu im Fenster unter „Verlauf“.",
            count(done, "Update"),
            failed
        )
    };
    if reboot {
        t.push_str(" Bitte den Rechner neu starten.");
    }
    t
}

/// Startet eine Aufgabe im Hintergrund – nur, wenn gerade keine läuft.
fn start(s: &Shared, what: &str, job: fn(&Shared)) -> bool {
    {
        let mut g = lock(s);
        if g.busy.is_some() {
            return false;
        }
        g.busy = Some(what.to_string());
        g.changed = true;
    }
    let s = s.clone();
    thread::spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&s))).is_err() {
            log("FEHLER  Tray: unerwarteter Fehler in einer Aufgabe");
        }
        let mut g = lock(&s);
        g.busy = None;
        g.installing = false;
        g.changed = true;
    });
    true
}

fn search_job(s: &Shared) {
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            log(&format!("FEHLER  Tray: {e:#}"));
            return;
        }
    };
    let found = search(&cfg);
    let total = found.total();
    let notify = {
        let mut g = lock(s);
        g.found = Some(found);
        g.last_search = Some(SystemTime::now());
        let new = total > g.notified_total;
        g.notified_total = total;
        new
    };
    if notify {
        proc::notify(
            "Updates verfügbar",
            &format!(
                "{} können installiert werden. Klicke auf das Symbol im Infobereich.",
                count(total, "Update")
            ),
        );
    }
    // Neue Version des Agenten: einmal melden; installiert wird im Fenster oder vom automatischen Lauf.
    if let selfupdate::Check::Available(v) = selfupdate::check() {
        let new = lock(s).notified_agent.as_ref() != Some(&v);
        if new {
            proc::notify(
                "Neue Version des Update-Agents",
                &format!("Version {v} ist da. Öffne den Update-Agent und klicke auf „Jetzt aktualisieren“."),
            );
            lock(s).notified_agent = Some(v);
        }
    }
    lock(s).restart |= selfupdate::replaced_on_disk();
}

fn install_job(s: &Shared) {
    if lock(s).found.is_none() {
        search_job(s);
    }
    let req = match &lock(s).found {
        Some(f) => Request::from_found(f),
        None => return,
    };
    if req.len() == 0 {
        return;
    }
    lock(s).installing = true;
    let status = |msg: &str| {
        let mut g = lock(s);
        g.busy = Some(msg.to_string());
        g.changed = true;
    };
    let text = match install(&req, &status) {
        Ok(o) => finished_text(
            o.result.done.len(),
            o.result.failed.len(),
            o.cancelled,
            proc::reboot_required(),
        ),
        Err(e) => {
            log(&format!("FEHLER  Tray: {e:#}"));
            format!("Die Updates konnten nicht installiert werden: {e:#}")
        }
    };
    proc::notify("Update-Agent", &text);
    {
        let mut g = lock(s);
        g.busy = Some("Suche nach Updates …".into());
        // Nicht gleich wieder „verfügbar“ melden, was eben nicht geklappt hat.
        g.notified_total = usize::MAX;
        g.changed = true;
    }
    search_job(s);
}

/// Wann hat das Fenster zuletzt etwas installiert?
fn changed_stamp() -> Option<SystemTime> {
    std::fs::metadata(proc::runtime_dir()?.join(CHANGED_STAMP))
        .and_then(|m| m.modified())
        .ok()
}

/// Fenster öffnen oder das offene nach vorn holen.
fn open_window() {
    if !gui::show_existing() {
        if let Err(e) = proc::spawn_self(&["gui"]) {
            log(&format!("FEHLER  Tray: {e:#}"));
        }
    }
}

fn make_icon(badge: bool) -> Result<Icon> {
    Ok(Icon::from_rgba(crate::kern::icon::rgba(32, badge), 32, 32)?)
}

struct Items {
    status: MenuItem,
    open: MenuItem,
    search: MenuItem,
    install: MenuItem,
    quit: MenuItem,
}

impl Items {
    fn refresh(&self, tray: &TrayIcon, g: &Status) {
        let total = g.found.as_ref().map(Found::total);
        self.status.set_text(status_text(g.busy.as_deref(), total));
        let idle = g.busy.is_none();
        self.search.set_enabled(idle);
        self.install.set_enabled(idle && total.unwrap_or(1) > 0);
        self.install.set_text(match total {
            Some(n) if n > 0 => format!("{} installieren", count(n, "Update")),
            _ => "Alle Updates installieren".into(),
        });
        // Während einer Installation nicht beenden (sie liefe sonst ohne Meldung weiter).
        self.quit.set_enabled(!g.installing);
        if let Ok(icon) = make_icon(total.unwrap_or(0) > 0) {
            let _ = tray.set_icon(Some(icon));
        }
    }
}

pub fn run() -> Result<()> {
    let Some(_instance) = proc::Lock::try_acquire(TRAY_LOCK) else {
        return Ok(()); // läuft schon
    };
    gtk::init().context("Keine grafische Sitzung für das Symbol im Infobereich")?;

    let items = Items {
        status: MenuItem::new("Noch nicht gesucht", false, None),
        open: MenuItem::new("Update-Agent öffnen", true, None),
        search: MenuItem::new("Jetzt nach Updates suchen", true, None),
        install: MenuItem::new("Alle Updates installieren", true, None),
        quit: MenuItem::new("Beenden", true, None),
    };
    let menu = Menu::new();
    menu.append_items(&[
        &items.status,
        &PredefinedMenuItem::separator(),
        &items.open,
        &items.search,
        &items.install,
        &PredefinedMenuItem::separator(),
        &items.quit,
    ])?;
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Update-Agent")
        .with_icon(make_icon(false)?);
    // Symbolbilder nicht im allgemeinen Temp-Ordner ablegen.
    if let Some(dir) = proc::runtime_dir() {
        builder = builder.with_temp_dir_path(dir);
    }
    let tray = builder.build().context("Symbol im Infobereich nicht verfügbar")?;

    let s: Shared = Arc::default();
    // Beim Start suchen – außer im Akkubetrieb, dann übernimmt das die Hintergrundsuche.
    if !proc::on_battery() {
        start(&s, "Suche nach Updates …", search_job);
    }

    // Hintergrundsuche: jede Minute nach der Uhr prüfen (ein langer Schlaf würde sich im Standby verschieben).
    let s2 = s.clone();
    thread::Builder::new()
        .name("hintergrundsuche".into())
        .spawn(move || {
            let mut seen_stamp = changed_stamp();
            loop {
                thread::sleep(Duration::from_secs(60));
                if selfupdate::replaced_on_disk() {
                    lock(&s2).restart = true;
                }
                let stamp = changed_stamp();
                let window_installed = stamp != seen_stamp;
                let elapsed = lock(&s2).last_search.map(|t| t.elapsed().ok());
                if (window_installed || search_due(elapsed, proc::on_battery()))
                    && start(&s2, "Suche nach Updates …", search_job)
                {
                    seen_stamp = stamp;
                }
            }
        })
        .context("Hintergrundsuche")?;

    // Menü-Klicks und Anzeige im GTK-Takt abarbeiten (alles am Symbol nur aus diesem Thread).
    let (open, search_id, install_id, quit) = (
        items.open.id().clone(),
        items.search.id().clone(),
        items.install.id().clone(),
        items.quit.id().clone(),
    );
    gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == open {
                open_window();
            } else if ev.id == search_id {
                start(&s, "Suche nach Updates …", search_job);
            } else if ev.id == install_id {
                start(&s, "Installiere Updates …", install_job);
            } else if ev.id == quit && !lock(&s).installing {
                gtk::main_quit();
                return gtk::glib::ControlFlow::Break;
            }
        }
        let mut g = lock(&s);
        if g.restart && g.busy.is_none() {
            // Neue Version: mit der neuen Datei weitermachen (gibt die Sperre frei).
            drop(g);
            log(&format!("FEHLER  Tray: {:#}", proc::restart_self(&["tray"])));
            lock(&s).restart = false;
            return gtk::glib::ControlFlow::Continue;
        }
        if std::mem::take(&mut g.changed) {
            items.refresh(&tray, &g);
        }
        gtk::glib::ControlFlow::Continue
    });
    gtk::main();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_search_waits_for_power() {
        assert!(search_due(None, false));
        assert!(!search_due(None, true));
        assert!(search_due(Some(None), false));
        assert!(!search_due(Some(Some(Duration::from_secs(60))), false));
        assert!(search_due(Some(Some(CHECK_INTERVAL)), false));
        assert!(!search_due(Some(Some(CHECK_INTERVAL)), true));
    }

    #[test]
    fn menu_says_what_is_going_on() {
        assert_eq!(status_text(None, None), "Noch nicht gesucht");
        assert_eq!(status_text(None, Some(0)), "Alles aktuell");
        assert_eq!(status_text(None, Some(1)), "1 Update verfügbar");
        assert_eq!(status_text(Some("Suche …"), Some(3)), "Suche …");
    }

    #[test]
    fn finished_text_is_plain() {
        assert_eq!(finished_text(3, 0, false, false), "3 Updates installiert.");
        assert_eq!(
            finished_text(0, 0, true, false),
            "Abgebrochen – es wurde nichts installiert."
        );
        assert!(finished_text(2, 1, false, true).ends_with("Bitte den Rechner neu starten."));
    }
}
