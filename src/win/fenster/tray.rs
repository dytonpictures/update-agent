//! Tray-Symbol mit Schnellmenü – Updates installieren, ohne das Fenster zu öffnen.
//!
//! Menü und Symbol gehören dem Haupt-Thread (Win32). Ein Thread-Timer auf dem
//! Haupt-Thread gleicht sie jede Sekunde mit dem gemeinsamen Zustand ab – das
//! funktioniert auch, wenn das Fenster versteckt ist und egui nicht zeichnet.

use crate::win::fenster::gui::{self, RowState, State};
use crate::win::system::ps;
use eframe::egui;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::PoisonError;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Was der Tray zum Arbeiten braucht (alles thread-sicher).
#[derive(Clone)]
pub struct Env {
    pub s: State,
    pub ctx: egui::Context,
    pub admin: bool,
    pub hwnd: isize,
}

#[derive(Clone, Debug)]
enum Action {
    Open,
    Search,
    InstallAll,
    InstallApps,
    InstallOne(String),
    UpdateAgent,
    Reboot,
    Quit,
}

struct Tray {
    icon: TrayIcon,
    status: MenuItem,
    all: MenuItem,
    apps_only: MenuItem,
    single: Submenu,
    single_items: Vec<MenuItem>,
    search: MenuItem,
    reboot: MenuItem,
    agent: MenuItem,
    actions: HashMap<MenuId, Action>,
    env: Env,
    last_sig: String,
    badge: bool,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// Angeklickte Menü-Aktionen, die nach dem muda-Ereignis ausgeführt werden.
    static PENDING: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

/// Führt vorgemerkte Menü-Aktionen aus – außerhalb des muda-Ereignisses.
fn run_pending() {
    let actions: Vec<Action> = PENDING.with(|p| p.borrow_mut().drain(..).collect());
    for action in actions {
        let env = TRAY.with(|t| t.borrow().as_ref().map(|t| t.env.clone()));
        if let Some(env) = env {
            perform(action, &env);
        }
    }
}

/// Ist das Tray-Symbol aktiv?
pub fn active() -> bool {
    TRAY.with(|t| t.borrow().is_some())
}

thread_local! {
    /// Läuft die installierte Kopie? (Beim Start festgehalten – nach einem Update ist sie umbenannt.)
    static INSTALLED_COPY: Cell<bool> = const { Cell::new(false) };
    static TICKS: Cell<u32> = const { Cell::new(0) };
}

/// Entfernt das Symbol (vor dem Beenden aufrufen, sonst bleibt ein "Geister-Symbol").
pub fn remove() {
    TRAY.with(|t| t.borrow_mut().take());
}

/// Legt Symbol und Menü an. Muss auf dem Haupt-Thread laufen.
pub fn install(env: Env) -> anyhow::Result<()> {
    let status = MenuItem::new("Update-Agent", false, None);
    let all = MenuItem::new("Alle Updates installieren", false, None);
    let apps_only = MenuItem::new("Nur Programme aktualisieren", false, None);
    let single = Submenu::new("Einzeln aktualisieren", true);
    let search = MenuItem::new("Nach Updates suchen", true, None);
    let reboot = MenuItem::new("Neu starten (Updates abschließen)", false, None);
    let agent = MenuItem::new(
        format!("Update-Agent {}", crate::win::agent::installer::VERSION),
        false,
        None,
    );
    let open = MenuItem::new("Fenster öffnen", true, None);
    let quit = MenuItem::new("Beenden", true, None);

    let menu = Menu::new();
    menu.append_items(&[
        &status,
        &PredefinedMenuItem::separator(),
        &all,
        &apps_only,
        &single,
        &search,
        &PredefinedMenuItem::separator(),
        &agent,
        &reboot,
        &open,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;

    let actions = HashMap::from([
        (all.id().clone(), Action::InstallAll),
        (apps_only.id().clone(), Action::InstallApps),
        (search.id().clone(), Action::Search),
        (reboot.id().clone(), Action::Reboot),
        (agent.id().clone(), Action::UpdateAgent),
        (open.id().clone(), Action::Open),
        (quit.id().clone(), Action::Quit),
    ]);

    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Update-Agent")
        .with_icon(make_icon(false)?)
        .build()?;

    // Linksklick: Fenster öffnen.
    let hwnd = env.hwnd;
    let ctx = env.ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            gui::win::show(hwnd);
            ctx.request_repaint();
        }
    }));

    // Menü-Klicks: Aktion nur vormerken und gleich danach ausführen.
    // muda ruft diesen Handler auf, während der angeklickte Eintrag noch ausgeliehen ist
    // (`item.borrow_mut()`). Würden wir hier das Menü ändern oder verwerfen (z. B. "Beenden"),
    // gäbe es "RefCell already borrowed" in einer Funktion ohne Unwind – der Prozess bricht ab.
    MenuEvent::set_event_handler(Some(|e: MenuEvent| {
        let action = TRAY.with(|t| t.borrow().as_ref().and_then(|t| t.actions.get(&e.id).cloned()));
        if let Some(action) = action {
            PENDING.with(|p| p.borrow_mut().push(action));
            timer::once(10, run_pending);
        }
    }));

    TRAY.with(|t| {
        *t.borrow_mut() = Some(Tray {
            icon,
            status,
            all,
            apps_only,
            single,
            single_items: Vec::new(),
            search,
            reboot,
            agent,
            actions,
            env,
            last_sig: String::new(),
            badge: false,
        })
    });

    // Sekündlicher Abgleich; holt zur Sicherheit auch Vorgemerktes nach, falls der Einmal-Timer fehlte.
    // Alle 10 Minuten und nach jeder Suche: Hat der geplante Task eine neuere Version installiert?
    INSTALLED_COPY.with(|c| c.set(crate::win::system::sys::running_installed()));
    timer::start(1000, || {
        run_pending();
        refresh();
        if INSTALLED_COPY.with(Cell::get) {
            let n = TICKS.with(|t| {
                t.set(t.get().wrapping_add(1));
                t.get()
            });
            restart_if_updated(n.is_multiple_of(600));
        }
    });
    refresh();
    Ok(())
}

fn perform(action: Action, env: &Env) {
    crate::win::agent::debug::trace(|| format!("Tray-Aktion: {action:?}"));
    let busy = env.s.lock().unwrap_or_else(PoisonError::into_inner).busy.is_some();
    let (s, ctx, admin) = (&env.s, &env.ctx, env.admin);
    // start_job prüft selbst noch einmal atomar, ob schon etwas läuft.
    match action {
        Action::Open => gui::win::show(env.hwnd),
        Action::Search => {
            gui::start_job(s, ctx, admin, gui::search);
        }
        Action::InstallAll => {
            gui::start_job(s, ctx, admin, |s, c, a| {
                gui::select_all(s, true);
                gui::install(s, c, a);
            });
        }
        Action::InstallApps => {
            gui::start_job(s, ctx, admin, |s, c, a| {
                gui::select_all(s, false);
                gui::install_with(s, c, a, false);
            });
        }
        Action::InstallOne(id) => {
            gui::start_job(s, ctx, admin, move |s, c, a| gui::install_one(s, c, a, &id));
        }
        Action::UpdateAgent => {
            gui::start_job(s, ctx, admin, gui::update_agent);
        }
        Action::Reboot if busy => {
            s.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .log("Neustart erst, wenn der Update-Agent fertig ist – bitte warten.");
            gui::win::show(env.hwnd);
        }
        Action::Reboot => {
            let msg = match ps::schedule_reboot(60) {
                Ok(()) => "Neustart in 1 Minute (abbrechen: shutdown /a)".to_string(),
                Err(e) => format!("Neustart konnte nicht geplant werden: {e:#}"),
            };
            s.lock().unwrap_or_else(PoisonError::into_inner).log(msg);
        }
        Action::Quit if busy => {
            s.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .log("Bitte warten, bis der Update-Agent fertig ist.");
            gui::win::show(env.hwnd);
        }
        Action::Quit => {
            remove();
            std::process::exit(0);
        }
    }
    ctx.request_repaint();
    refresh();
}

/// Gleicht Menü, Tooltip und Symbol mit dem Zustand ab (nur bei Änderungen).
/// Startet die neu installierte Version, sobald nichts mehr läuft. Auf dem Haupt-Thread.
fn restart_if_updated(periodic: bool) {
    let Some(env) = TRAY.with(|t| t.borrow().as_ref().map(|t| t.env.clone())) else {
        return;
    };
    let (busy, hwnd) = {
        let mut g = env.s.lock().unwrap_or_else(PoisonError::into_inner);
        let busy = g.busy.is_some();
        if !(periodic || g.restart_check) || busy {
            return;
        }
        g.restart_check = false;
        (busy, g.hwnd)
    };
    let installed = crate::win::agent::installer::installed_version();
    if !gui::should_restart(installed.as_deref(), crate::win::agent::installer::VERSION, busy) {
        return;
    }
    // Einzelinstanz freigeben, sonst holt die neue Version nur dieses Fenster nach vorn.
    gui::win::release_instance();
    match crate::win::agent::installer::launch_installed_with(!gui::win::is_visible(hwnd)) {
        Ok(()) => {
            remove();
            std::process::exit(0);
        }
        Err(e) => {
            // Weiterlaufen wie bisher; Einzelinstanz wieder übernehmen.
            gui::win::focus_existing_instance();
            env.s
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .log(format!("Neue Version konnte nicht gestartet werden: {e:#}"));
        }
    }
}

fn refresh() {
    TRAY.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.refresh();
        }
    });
}

impl Tray {
    fn refresh(&mut self) {
        // Zustand kurz lesen, dann Sperre wieder freigeben.
        let (busy, searched, reboot, n_win, pending, agent_update, agent_note, agent_auto) = {
            let g = self.env.s.lock().unwrap_or_else(PoisonError::into_inner);
            let pending: Vec<(String, String)> = g
                .apps
                .iter()
                .filter(|r| r.state != RowState::Ok && !r.excluded)
                .map(|r| {
                    let to = r.target_version();
                    (
                        r.up.id.clone(),
                        format!(
                            "{}   {} {} {}",
                            r.up.name,
                            r.up.version,
                            crate::win::quellen::apps::arrow(&r.up.version, to),
                            to
                        ),
                    )
                })
                .collect();
            (
                g.busy.clone(),
                g.searched,
                g.reboot_pending,
                g.win_regular_count(),
                pending,
                g.agent_update.as_ref().map(|r| r.version.clone()),
                g.agent_update_note.clone(),
                g.agent_auto,
            )
        };

        // Alles ist installierbar: Chocolatey und Windows Update laufen ohne Adminrechte über eine UAC-Abfrage.
        let total = pending.len() + n_win;
        let status = match &busy {
            Some(b) => b.clone(),
            None if !searched => "Noch nicht gesucht".into(),
            None if total == 0 => "Alles aktuell".into(),
            None => format!("{} verfügbar", crate::kern::text::count(total, "Update")),
        };

        // Labels statt IDs: so fällt auch eine im Fenster geänderte Zielversion auf.
        let labels: Vec<&str> = pending.iter().map(|p| p.1.as_str()).collect();
        let sig = format!(
            "{status}|{reboot}|{n_win}|{agent_update:?}|{agent_note:?}|{agent_auto}|{}",
            labels.join("\u{1f}")
        );
        if sig == self.last_sig {
            return;
        }
        self.last_sig = sig;

        let idle = busy.is_none();
        self.status.set_text(format!("Update-Agent: {status}"));
        self.all.set_text(format!("Alle Updates installieren ({total})"));
        self.all.set_enabled(idle && total > 0);
        self.apps_only.set_enabled(idle && !pending.is_empty());
        self.search.set_enabled(idle);
        // Nie mitten in einer Installation neu starten.
        self.reboot.set_enabled(reboot && idle);
        let (text, clickable) = agent_menu_text(agent_update.as_deref(), agent_note.as_deref(), agent_auto);
        self.agent.set_text(text);
        self.agent.set_enabled(idle && clickable);

        // Untermenü "Einzeln aktualisieren" neu aufbauen.
        for item in self.single_items.drain(..) {
            self.actions.remove(item.id());
            let _ = self.single.remove(&item);
        }
        if pending.is_empty() {
            let none = MenuItem::new("Keine Programm-Updates", false, None);
            let _ = self.single.append(&none);
            self.single_items.push(none);
        }
        for (id, label) in pending.iter() {
            let item = MenuItem::new(label, idle, None);
            let _ = self.single.append(&item);
            self.actions.insert(item.id().clone(), Action::InstallOne(id.clone()));
            self.single_items.push(item);
        }
        self.single
            .set_text(format!("Einzeln aktualisieren ({})", pending.len()));

        let mut tip = format!("Update-Agent – {status}");
        if reboot {
            tip.push_str(" · Neustart nötig");
        }
        if let Some(v) = &agent_update {
            if agent_auto {
                tip.push_str(&format!(" · Agent {v} kommt mit den automatischen Updates"));
            } else {
                tip.push_str(&format!(" · Agent {v} ist bereit"));
            }
        }
        let _ = self.icon.set_tooltip(Some(tip.chars().take(120).collect::<String>()));

        let badge = total > 0 || reboot || agent_update.is_some();
        if badge != self.badge {
            self.badge = badge;
            if let Ok(icon) = make_icon(badge) {
                let _ = self.icon.set_icon(Some(icon));
            }
        }
    }
}

/// Text und Klickbarkeit des Agent-Update-Eintrags – immer sagen, woran man ist.
fn agent_menu_text(update: Option<&str>, note: Option<&str>, auto: bool) -> (String, bool) {
    match (update, note) {
        // Kommt ohnehin mit den automatischen Updates – hier nur, wer nicht warten will.
        (Some(v), _) if auto => (format!("Update-Agent {v} jetzt installieren"), true),
        (Some(v), _) => (format!("Agent auf Version {v} aktualisieren"), true),
        (None, Some(n)) if n == crate::kern::ota::NOT_CONFIGURED => {
            ("Agent-Updates: in diesem Build nicht eingerichtet".into(), false)
        }
        (None, Some(_)) => ("Agent-Update-Prüfung fehlgeschlagen (Details im Fenster)".into(), false),
        (None, None) => (
            format!("Update-Agent ist aktuell ({})", crate::win::agent::installer::VERSION),
            false,
        ),
    }
}

fn make_icon(badge: bool) -> anyhow::Result<tray_icon::Icon> {
    Ok(tray_icon::Icon::from_rgba(crate::kern::icon::rgba(32, badge), 32, 32)?)
}

/// Thread-Timer auf dem Haupt-Thread (wird von dessen Nachrichtenschleife ausgeführt).
mod timer {
    use std::cell::Cell;

    type TimerProc = unsafe extern "system" fn(isize, u32, usize, u32);

    #[link(name = "user32")]
    extern "system" {
        fn SetTimer(hwnd: isize, id: usize, ms: u32, f: Option<TimerProc>) -> usize;
    }

    thread_local! {
        static CALLBACK: Cell<Option<fn()>> = const { Cell::new(None) };
        static ONCE: Cell<Option<fn()>> = const { Cell::new(None) };
    }

    #[link(name = "user32")]
    extern "system" {
        fn KillTimer(hwnd: isize, id: usize) -> i32;
    }

    unsafe extern "system" fn on_timer(_: isize, _: u32, _: usize, _: u32) {
        if let Some(f) = CALLBACK.with(Cell::get) {
            f();
        }
    }

    unsafe extern "system" fn on_once(_: isize, _: u32, id: usize, _: u32) {
        KillTimer(0, id);
        if let Some(f) = ONCE.with(Cell::get) {
            f();
        }
    }

    /// Wiederholender Timer.
    pub fn start(ms: u32, f: fn()) {
        CALLBACK.with(|c| c.set(Some(f)));
        unsafe {
            SetTimer(0, 0, ms, Some(on_timer));
        }
    }

    /// Einmaliger Timer: `f` läuft aus der Nachrichtenschleife, also NACH dem aktuellen Ereignis.
    pub fn once(ms: u32, f: fn()) {
        ONCE.with(|c| c.set(Some(f)));
        unsafe {
            SetTimer(0, 0, ms, Some(on_once));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kern::ota::NOT_CONFIGURED;

    #[test]
    fn agent_menu_text_tells_what_is_going_on() {
        let v = crate::win::agent::installer::VERSION;
        assert_eq!(
            agent_menu_text(Some("9.9.9"), None, false),
            ("Agent auf Version 9.9.9 aktualisieren".to_string(), true)
        );
        assert_eq!(
            agent_menu_text(Some("9.9.9"), None, true),
            ("Update-Agent 9.9.9 jetzt installieren".to_string(), true)
        );
        assert_eq!(
            agent_menu_text(None, None, false),
            (format!("Update-Agent ist aktuell ({v})"), false)
        );
        assert_eq!(
            agent_menu_text(None, Some(NOT_CONFIGURED), false),
            ("Agent-Updates: in diesem Build nicht eingerichtet".to_string(), false)
        );
        // Offline oder GitHub nicht erreichbar – NICHT als „nicht eingerichtet“ ausgeben.
        assert_eq!(
            agent_menu_text(None, Some("Agent-Update konnte nicht geprüft werden: offline"), false),
            (
                "Agent-Update-Prüfung fehlgeschlagen (Details im Fenster)".to_string(),
                false
            )
        );
    }
}
