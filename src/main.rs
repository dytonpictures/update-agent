#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("Der Update-Agent läuft bisher nur unter Windows und Linux (Ubuntu). macOS folgt später.");
    std::process::exit(2);
}

#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod choco;
#[cfg(windows)]
mod debug;
#[cfg(windows)]
mod elevated;
#[cfg(windows)]
mod gui;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(not(windows), allow(dead_code))]
mod icon;
#[cfg(windows)]
mod installer;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod office;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(not(windows), allow(dead_code))]
mod ota;
#[cfg(windows)]
mod ps;
#[cfg(windows)]
mod report;
#[cfg(windows)]
mod restore;
#[cfg(windows)]
mod schedule;
#[cfg(windows)]
mod selfupdate;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod sys;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(not(windows), allow(dead_code))]
mod text;
#[cfg(windows)]
mod tray;
#[cfg(any(windows, target_os = "linux"))]
mod version;
#[cfg(windows)]
mod winget;
#[cfg(windows)]
mod winupdate;

#[cfg(windows)]
use anyhow::{bail, Context, Result};
#[cfg(windows)]
use clap::{Parser, Subcommand};
#[cfg(windows)]
use std::io::{self, BufRead, Write};
#[cfg(windows)]
use std::process::ExitCode;
#[cfg(windows)]
use store::{log, Config};

/// Versionsanzeige; der Debug-Build ist daran erkennbar.
const VERSION: &str = if cfg!(feature = "debug-tools") {
    concat!(env!("CARGO_PKG_VERSION"), "+debug")
} else {
    env!("CARGO_PKG_VERSION")
};

#[derive(Parser)]
#[command(
    name = "update-agent",
    version = VERSION,
    about = "Einfacher Update-Agent für Windows- und Programm-Updates"
)]
#[cfg(windows)]
struct Cli {
    /// Ohne Befehl startet die grafische Oberfläche.
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
#[cfg(windows)]
enum Cmd {
    /// Grafische Oberfläche öffnen (Standard ohne Befehl)
    Gui {
        /// Unsichtbar im Infobereich (Tray) starten
        #[arg(long)]
        tray: bool,
    },
    /// Zeigt verfügbare Updates an (ändert nichts)
    Check {
        #[command(flatten)]
        scope: Scope,
    },
    /// Installiert verfügbare Updates
    Update {
        #[command(flatten)]
        scope: Scope,
        /// Nicht nachfragen
        #[arg(short, long)]
        yes: bool,
        /// Bei Bedarf automatisch neu starten (5 Minuten Vorwarnung)
        #[arg(long)]
        reboot: bool,
        /// Ohne Konsolenfenster (für den geplanten Task): Ergebnis nur im Log
        #[arg(long, requires = "yes")]
        quiet: bool,
    },
    /// Bestimmte Version eines Programms installieren (auch ältere = Downgrade)
    Install {
        /// winget-ID (z. B. Mozilla.Firefox), mit --choco ein Chocolatey-Paketname, oder "office"
        id: String,
        /// Gewünschte Version
        #[arg(long)]
        version: String,
        /// Über Chocolatey statt winget (Admin nötig)
        #[arg(long)]
        choco: bool,
    },
    /// Verfügbare Versionen eines Programms anzeigen ("office" für Microsoft 365/Office)
    Versions {
        id: String,
        #[arg(long)]
        choco: bool,
    },
    /// Programme von automatischen Updates ausschließen
    Exclude {
        #[command(subcommand)]
        action: ExcludeCmd,
    },
    /// Automatische Updates über die Aufgabenplanung einrichten
    Schedule {
        /// Uhrzeit (HH:MM)
        #[arg(long, default_value = "03:00")]
        time: String,
        /// Nur wöchentlich an diesem Tag (MON, TUE, WED, THU, FRI, SAT, SUN)
        #[arg(long)]
        day: Option<String>,
        /// Geplanten Task entfernen
        #[arg(long, conflicts_with_all = ["time", "day", "show"])]
        remove: bool,
        /// Geplanten Task anzeigen
        #[arg(long)]
        show: bool,
    },
    /// Auf diesem PC installieren: C:\Program Files\UpdateAgent, Apps & Features, Startmenü
    #[command(alias = "setup")]
    InstallSelf {
        /// Mit Windows starten (im Infobereich)
        #[arg(long)]
        autostart: bool,
        /// Keine Startmenü-Verknüpfung anlegen
        #[arg(long)]
        no_start_menu: bool,
        /// Keine Verknüpfung auf dem Desktop anlegen
        #[arg(long)]
        no_desktop: bool,
        /// Updates automatisch installieren um diese Uhrzeit (HH:MM)
        #[arg(long, value_name = "HH:MM")]
        schedule: Option<String>,
        /// Nur an diesem Wochentag (MON, TUE, WED, THU, FRI, SAT, SUN)
        #[arg(long, requires = "schedule")]
        day: Option<String>,
        /// Danach die Oberfläche starten
        #[arg(long)]
        launch: bool,
        /// (intern) Diesen Prozess nicht beenden – der Aufrufer eines Selbst-Updates
        #[arg(long, hide = true)]
        keep_pid: Option<u32>,
        /// (intern) Autostart (HKCU) dem Aufrufer überlassen
        #[arg(long, hide = true)]
        skip_user: bool,
    },
    /// Vom PC entfernen (Konfiguration und Log bleiben, außer mit --purge)
    Uninstall {
        /// Ohne Rückfrage
        #[arg(long)]
        quiet: bool,
        /// Auch Konfiguration und Log löschen
        #[arg(long)]
        purge: bool,
        /// (intern) Diesen Prozess nicht beenden – das Fenster, das die Deinstallation auslöst
        #[arg(long, hide = true)]
        keep_pid: Option<u32>,
        /// (intern) Autostart, Benachrichtigungs-ID und Profilordner dem Aufrufer überlassen
        #[arg(long, hide = true)]
        skip_user: bool,
    },
    /// Testbenachrichtigung anzeigen
    TestNotification,
    /// (intern) Geprüfte neue Version installieren – läuft in der installierten Kopie mit Adminrechten
    #[command(hide = true)]
    InstallVerified {
        #[arg(long)]
        from: std::path::PathBuf,
        #[arg(long)]
        autostart: bool,
        #[arg(long)]
        no_start_menu: bool,
        #[arg(long)]
        no_desktop: bool,
        #[arg(long)]
        keep_pid: Option<u32>,
        #[arg(long)]
        skip_user: bool,
    },
    /// Update-Agent selbst aktualisieren (signiertes Update aus dem öffentlichen Release)
    SelfUpdate {
        /// Nur prüfen, nichts installieren
        #[arg(long)]
        check: bool,
    },
    /// Update-Kanal des Agenten anzeigen oder ändern: stable (Standard) oder beta (auch Vorabversionen)
    Channel {
        /// Neuer Kanal (ändern braucht Administratorrechte)
        #[arg(value_parser = ["stable", "beta"])]
        kanal: Option<String>,
    },
    /// (intern) Admin-Teile einer Installation aus der Oberfläche ausführen
    /// Signierschlüssel für Agent-Updates erzeugen (einmalig, auf dem eigenen PC)
    #[command(hide = true)]
    GenSigningKey {
        /// Ordner für signing-key.secret.txt und signing-key.pub.txt
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Manifest für ein Release erzeugen (CI)
    #[command(hide = true)]
    MakeManifest {
        /// Architektur=Pfad, z. B. x64=target/release/update-agent.exe (mehrfach)
        #[arg(long, required_unless_present = "deb", conflicts_with = "deb")]
        exe: Vec<String>,
        /// Linux-Paket (.deb) – erzeugt stattdessen das Linux-Manifest (manifest-linux.json)
        #[arg(long)]
        deb: Option<std::path::PathBuf>,
        #[arg(long)]
        version: String,
        /// Datei mit den Release-Notizen
        #[arg(long)]
        notes: std::path::PathBuf,
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Manifest signieren (CI, Schlüssel aus UPDATE_SIGNING_KEY)
    #[command(hide = true)]
    SignManifest {
        #[arg(long = "in")]
        input: std::path::PathBuf,
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Manifest mit dem eingebauten öffentlichen Schlüssel prüfen (CI)
    #[command(hide = true)]
    VerifyManifest {
        #[arg(long = "in")]
        input: std::path::PathBuf,
        #[arg(long)]
        sig: std::path::PathBuf,
        /// Linux-Manifest prüfen
        #[arg(long)]
        linux: bool,
    },
    #[command(hide = true)]
    ElevatedInstall {
        /// Chocolatey-Paket: "id" oder "id=version"
        #[arg(long)]
        choco: Vec<String>,
        /// Windows-Updates installieren (die normalen, ohne optionale)
        #[arg(long)]
        windows: bool,
        /// Optionales Windows-Update (UpdateID), nur wenn angehakt
        #[arg(long = "windows-optional")]
        windows_optional: Vec<String>,
        /// Ergebnisdatei (JSON)
        #[arg(long)]
        result: std::path::PathBuf,
    },
    /// Zeigt die letzten Log-Einträge
    Log {
        #[arg(short, long, default_value_t = 30)]
        lines: usize,
    },
}

#[derive(clap::Args, Clone, Copy)]
#[cfg(windows)]
struct Scope {
    /// Nur Programme (winget und – falls installiert – Chocolatey)
    #[arg(long, conflicts_with = "windows")]
    apps: bool,
    /// Nur Windows Update
    #[arg(long)]
    windows: bool,
}

#[cfg(windows)]
impl Scope {
    fn apps(self) -> bool {
        self.apps || !self.windows
    }
    fn windows(self) -> bool {
        self.windows || !self.apps
    }
}

#[derive(Subcommand)]
#[cfg(windows)]
enum ExcludeCmd {
    /// winget-ID ausschließen (z. B. Mozilla.Firefox)
    Add { id: String },
    /// Ausschluss wieder entfernen
    Remove { id: String },
    /// Alle Ausschlüsse anzeigen
    List,
}

#[cfg(windows)]
fn main() -> ExitCode {
    // Abstürze immer ins Log schreiben – die Oberfläche hat keine sichtbare Konsole.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(&format!("ABSTURZ: {info}"));
        report::note_problem(&format!("Absturz: {info}"));
        default_hook(info);
    }));

    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("Fehler: {e:#}");
            log(&format!("FEHLER: {e:#}"));
            report::note_problem(&format!("Fehler: {e:#}"));
            ExitCode::from(2)
        }
    }
}

/// Gibt `Ok(false)` zurück, wenn einzelne Updates fehlgeschlagen sind.
#[cfg(windows)]
fn run(cli: Cli) -> Result<bool> {
    match cli.cmd.unwrap_or(Cmd::Gui { tray: false }) {
        Cmd::Gui { tray } => gui::run(tray).map(|_| true),
        Cmd::Check { scope } => check(scope),
        Cmd::Update {
            scope,
            yes,
            reboot,
            quiet,
        } => {
            if quiet {
                // Ein Fenster, das jemand nachts schließt, bräche sonst die Updates ab.
                gui::win::detach_console();
            }
            update(scope, yes, reboot, quiet)
        }
        Cmd::Install { id, version, choco } => {
            let _lock = sys::WorkLock::try_acquire().context(sys::BUSY_ELSEWHERE)?;
            let up = package(&id, choco);
            println!(">> Installiere {id} {version} über {} ...", up.source.label());
            let line = format!("[{}] {id} -> {version} (gezielt)", up.source.label());
            match apps::install_version(&up, &version, false) {
                Ok(done) => {
                    let reboot = done == apps::Installed::RebootRequired;
                    log(&format!(
                        "OK      {line}{}",
                        if reboot { " (Neustart nötig)" } else { "" }
                    ));
                    if reboot {
                        println!("Neustart nötig, um abzuschließen.");
                    }
                    println!("Fertig. Tipp: Bei einem Downgrade mit 'update-agent exclude add {id}' verhindern,");
                    println!("dass das nächste Update wieder auf die neueste Version geht.");
                    Ok(true)
                }
                Err(e) => {
                    log(&format!("FEHLER  {line} – {e:#}"));
                    eprintln!("Installation fehlgeschlagen: {e:#}");
                    Ok(false)
                }
            }
        }
        Cmd::Versions { id, choco } => {
            let vs = apps::list_versions(&package(&id, choco))?;
            if vs.is_empty() {
                println!("Keine Versionen gefunden – stimmt die ID? (winget: exakte ID wie 'Mozilla.Firefox')");
            }
            for v in vs {
                println!("  {v}");
            }
            Ok(true)
        }
        Cmd::Exclude { action } => exclude(action),
        Cmd::Schedule {
            time,
            day,
            remove,
            show,
        } => {
            if remove {
                schedule::remove()?;
                println!("Geplanter Task '{}' entfernt.", schedule::TASK_NAME);
            } else if show {
                print!("{}", schedule::show()?);
            } else {
                validate_time(&time)?;
                schedule::create(&time, day.as_deref())?;
                let when = day.map(|d| format!("jeden {d}")).unwrap_or_else(|| "täglich".into());
                println!("Automatische Updates eingerichtet: {when} um {time}.");
                println!(
                    "Hinweis: Der Task läuft, wenn du angemeldet bist; das Log findest du mit 'update-agent log'."
                );
            }
            Ok(true)
        }
        Cmd::InstallSelf {
            autostart,
            no_start_menu,
            no_desktop,
            schedule,
            day,
            launch,
            keep_pid,
            skip_user,
        } => {
            let opts = installer::Options {
                autostart,
                start_menu: !no_start_menu,
                desktop: !no_desktop,
                schedule: schedule.map(|t| (t, day)),
                keep_pid,
                skip_user,
                stop_running: true,
            };
            install_self(&opts, launch)
        }
        Cmd::Uninstall {
            quiet,
            purge,
            keep_pid,
            skip_user,
        } => uninstall(quiet, purge, keep_pid, skip_user),
        Cmd::GenSigningKey { out } => gen_signing_key(&out),
        Cmd::MakeManifest {
            exe,
            deb,
            version,
            notes,
            out,
        } => {
            let notes = std::fs::read_to_string(&notes).with_context(|| format!("{} nicht lesbar", notes.display()))?;
            let notes = notes.trim_start_matches('\u{feff}');
            if let Some(deb) = deb {
                let bytes = std::fs::read(&deb).with_context(|| format!("{} nicht lesbar", deb.display()))?;
                std::fs::write(&out, ota::make_linux_manifest(&version, &bytes, notes)?)?;
                println!("Linux-Manifest geschrieben: {}", out.display());
                return Ok(true);
            }
            let mut files = Vec::new();
            for spec in &exe {
                let (arch, path) = spec
                    .split_once('=')
                    .with_context(|| format!("--exe erwartet Architektur=Pfad, nicht '{spec}'"))?;
                let bytes = std::fs::read(path).with_context(|| format!("{path} nicht lesbar"))?;
                files.push((arch.to_string(), bytes));
            }
            let refs: Vec<(&str, &[u8])> = files.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
            std::fs::write(&out, ota::make_manifest(&version, &refs, notes)?)?;
            println!("Manifest geschrieben: {}", out.display());
            Ok(true)
        }
        Cmd::SignManifest { input, out } => {
            let seed = std::env::var("UPDATE_SIGNING_KEY").context("UPDATE_SIGNING_KEY fehlt")?;
            let seed = ota::decode_key(&seed).context("UPDATE_SIGNING_KEY ist ungültig")?;
            let json = std::fs::read(&input)?;
            std::fs::write(&out, ota::sign(&json, &seed))?;
            println!("Signatur geschrieben: {}", out.display());
            Ok(true)
        }
        Cmd::VerifyManifest { input, sig, linux } => {
            let key = ota::public_key().context(ota::NOT_CONFIGURED)?;
            let platform = if linux {
                ota::Platform::Linux
            } else {
                ota::Platform::Windows
            };
            let m = ota::verify_for(platform, &std::fs::read(&input)?, &std::fs::read_to_string(&sig)?, &key)?;
            println!("Signatur gültig: Version {} ({} Datei(en))", m.version, m.files.len());
            Ok(true)
        }
        Cmd::ElevatedInstall {
            choco,
            windows,
            windows_optional,
            result,
        } => {
            let choice = winupdate::WinChoice {
                regular: windows,
                optional_ids: windows_optional,
            };
            elevated::run(&choco, &choice, &result)?;
            Ok(true)
        }
        Cmd::InstallVerified {
            from,
            autostart,
            no_start_menu,
            no_desktop,
            keep_pid,
            skip_user,
        } => {
            let opts = installer::Options {
                autostart,
                start_menu: !no_start_menu,
                desktop: !no_desktop,
                schedule: None,
                keep_pid,
                skip_user,
                stop_running: true,
            };
            let result = selfupdate::install_verified(&from, &opts);
            match &result {
                // VERSION wäre hier die alte, prüfende Kopie – die neue meldet sich beim ersten Start selbst.
                Ok(()) => log(&format!(
                    "Agent-Update geprüft und installiert (bisher Version {}).",
                    installer::VERSION
                )),
                Err(e) => log(&format!("Agent-Update abgebrochen: {e:#}")),
            }
            result.map(|_| true)
        }
        Cmd::SelfUpdate { check } => self_update(check),
        Cmd::Channel { kanal } => {
            use selfupdate::Channel;
            if let Some(k) = kanal {
                let c = if k == "beta" { Channel::Beta } else { Channel::Stable };
                selfupdate::set_channel(c)?;
                log(&format!("Update-Kanal: {k}"));
            }
            match selfupdate::channel() {
                Channel::Beta => println!("Update-Kanal: beta (auch Vorabversionen)"),
                Channel::Stable => println!("Update-Kanal: stable (nur freigegebene Versionen)"),
            }
            Ok(true)
        }
        Cmd::TestNotification => {
            notify::test()?;
            println!("Testbenachrichtigung gesendet.");
            Ok(true)
        }
        Cmd::Log { lines } => {
            let path = store::log_path();
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let all: Vec<&str> = text.lines().collect();
                    for l in &all[all.len().saturating_sub(lines)..] {
                        println!("{l}");
                    }
                }
                Err(_) => println!("Noch kein Log vorhanden ({}).", path.display()),
            }
            Ok(true)
        }
    }
}

#[cfg(windows)]
fn check(scope: Scope) -> Result<bool> {
    let cfg = Config::load()?;
    if scope.apps() {
        println!("== Programm-Updates ==");
        let found = apps::find(&cfg);
        for e in &found.errors {
            eprintln!("  Fehler: {e}");
        }
        if found.office_available {
            println!("  (Microsoft 365/Office erkannt)");
        }
        if found.choco_available {
            println!("  (Chocolatey erkannt – Updates brauchen Administratorrechte)");
        }
        if found.upgrades.is_empty() {
            println!("  Alles aktuell.");
        }
        for u in &found.upgrades {
            let mark = if cfg.is_excluded(&u.id) {
                "  [ausgeschlossen]"
            } else {
                ""
            };
            let arrow = apps::arrow(&u.version, &u.available);
            println!(
                "  {:<40} {} {arrow} {}{}",
                trunc(&u.name, 40),
                u.version,
                u.available,
                mark
            );
            println!("  {:<40} ({}: {})", "", u.source.label(), u.id);
        }
        println!();
    }
    if scope.windows() {
        println!("== Windows Update ==");
        println!("  Suche läuft (kann etwas dauern)...");
        let ups = winupdate::search()?;
        if ups.is_empty() {
            println!("  Alles aktuell.");
        }
        for u in &ups {
            println!("  {}", win_cli_line(u));
        }
        println!();
    }
    if ps::reboot_pending() {
        println!("!! Windows wartet auf einen Neustart, um Updates abzuschließen.");
    }
    Ok(true)
}

/// Zeile für `check`/`update`: Titel, KB und Hinweis bei optionalen Updates.
#[cfg(windows)]
fn win_cli_line(u: &winupdate::WinUpdate) -> String {
    let mut s = format!("{} [{}]", u.title, u.kb);
    if u.optional {
        s.push_str("  (optional – wird nicht automatisch installiert)");
    }
    s
}

#[cfg(windows)]
fn update(scope: Scope, yes: bool, reboot: bool, quiet: bool) -> Result<bool> {
    let cfg = Config::load()?;
    let admin = ps::is_admin();
    let mut do_windows = scope.windows();
    if do_windows && !admin {
        if scope.windows {
            bail!("Windows-Updates brauchen Administratorrechte. Bitte Terminal 'Als Administrator ausführen'.");
        }
        println!("Hinweis: Windows-Updates werden übersprungen – dafür als Administrator starten.\n");
        do_windows = false;
    }
    let mut all_ok = true;
    log(&format!(
        "Update gestartet (apps={}, windows={do_windows})",
        scope.apps()
    ));

    // --- Programme ---
    let apps: Vec<apps::Upgrade> = if scope.apps() {
        let found = apps::find(&cfg);
        for e in &found.errors {
            eprintln!("Fehler: {e}");
            log(&format!("FEHLER: {e}"));
            all_ok = false;
        }
        let (ok, skipped): (Vec<_>, Vec<_>) = found
            .upgrades
            .into_iter()
            .filter(|u| !cfg.is_excluded(&u.id))
            .partition(|u| admin || !u.source.needs_admin());
        if !skipped.is_empty() {
            println!(
                "Hinweis: {} übersprungen – dafür als Administrator starten.\n",
                text::count(skipped.len(), "Chocolatey-Update")
            );
        }
        ok
    } else {
        Vec::new()
    };

    if scope.apps() {
        println!("== Programm-Updates ==");
        if apps.is_empty() {
            println!("  Alles aktuell.");
        }
        for u in &apps {
            let arrow = apps::arrow(&u.version, &u.available);
            println!(
                "  {} ({} {arrow} {}) [{}]",
                u.name,
                u.version,
                u.available,
                u.source.label()
            );
        }
        println!();
    }

    let mut win_count = 0;
    if do_windows {
        println!("== Windows Update ==\n  Suche läuft...");
        // Ein Fehler hier darf die Programm-Updates nicht verhindern (geplanter Task).
        match winupdate::search() {
            Ok(ups) => {
                // Optionale Updates (Treiber, Vorschau) installiert `update` nie – nur in der Oberfläche.
                win_count = ups.iter().filter(|u| !u.optional).count();
                if ups.is_empty() {
                    println!("  Alles aktuell.");
                }
                for u in &ups {
                    println!("  {}", win_cli_line(u));
                }
            }
            Err(e) => {
                all_ok = false;
                eprintln!("  Fehler: {e:#}");
                log(&format!("FEHLER: {e:#}"));
            }
        }
        println!();
    }

    if apps.is_empty() && win_count == 0 {
        println!("Nichts zu tun.");
        log("Keine Updates verfügbar.");
        // Der Agent selbst kann trotzdem eine neue Version haben (nur im geplanten Task).
        if unattended_agent_update_allowed(&cfg, admin, quiet) {
            if let Some(_lock) = sys::WorkLock::try_acquire() {
                if let Some(v) = self_update_unattended() {
                    if let Some(body) = run_summary(0, 0, false, Some(&v)) {
                        notify::toast("Automatische Updates", &body);
                    }
                }
            }
        }
        return Ok(all_ok);
    }

    if !yes && !confirm("Diese Updates jetzt installieren?")? {
        println!("Abgebrochen.");
        return Ok(true);
    }

    // Nie zwei Installationen gleichzeitig (z. B. geplanter Task + offenes Fenster).
    let Some(_lock) = sys::WorkLock::try_acquire() else {
        log(sys::BUSY_ELSEWHERE);
        bail!(sys::BUSY_ELSEWHERE);
    };
    if admin {
        if let Some(msg) = restore::before_updates(&cfg) {
            println!("{msg}");
            log(&msg);
        }
    }

    let mut needs_reboot = false;
    let (mut n_ok, mut n_failed) = (0usize, 0usize);
    for u in &apps {
        println!("\n>> Aktualisiere {} ...", u.name);
        let line = format!("[{}] {} {} -> {}", u.source.label(), u.id, u.version, u.available);
        match apps::upgrade(u, quiet) {
            Ok(apps::Installed::Done) => {
                n_ok += 1;
                log(&format!("OK      {line}"));
            }
            Ok(apps::Installed::RebootRequired) => {
                n_ok += 1;
                needs_reboot = true;
                println!("   Neustart nötig, um abzuschließen.");
                log(&format!("OK      {line} (Neustart nötig)"));
            }
            Err(e) => {
                all_ok = false;
                n_failed += 1;
                eprintln!("   Update von {} fehlgeschlagen: {e:#}", u.id);
                log(&format!("FEHLER  {line} – {e:#}"));
            }
        }
    }

    if win_count > 0 {
        println!("\n>> Windows-Updates werden heruntergeladen und installiert (kann lange dauern)...");
        match winupdate::install_all() {
            Ok(summary) => {
                for r in &summary.results {
                    println!("   {}", r.line());
                    log(&format!("WINUPD  {}", r.line()));
                    if r.code == 2 {
                        n_ok += 1;
                    } else {
                        all_ok = false;
                        n_failed += 1;
                    }
                }
                needs_reboot |= summary.reboot_required;
            }
            Err(e) => {
                all_ok = false;
                n_failed += 1;
                eprintln!("   Windows Update fehlgeschlagen: {e:#}");
                log(&format!("FEHLER  Windows Update – {e:#}"));
            }
        }
    }
    needs_reboot |= ps::reboot_pending();

    println!();
    println!(
        "{}",
        if all_ok {
            "Fertig – alle Updates erfolgreich."
        } else {
            "Fertig – einige Updates sind fehlgeschlagen (siehe 'update-agent log')."
        }
    );
    log(&format!(
        "Update beendet (erfolgreich={all_ok}, neustart_noetig={needs_reboot})"
    ));
    // Ohne Konsole (geplanter Task) sieht sonst niemand, was passiert ist.
    // Zuletzt der Agent selbst – nach den Updates, damit ein Fehler hier nichts anderes aufhält.
    let agent = if unattended_agent_update_allowed(&cfg, admin, quiet) {
        self_update_unattended()
    } else {
        None
    };
    if quiet {
        if let Some(body) = run_summary(n_ok, n_failed, needs_reboot, agent.as_deref()) {
            notify::toast("Automatische Updates", &body);
        }
    }

    if needs_reboot {
        if reboot {
            println!("Neustart in 5 Minuten (abbrechen mit: shutdown /a).");
            log("Neustart in 5 Minuten geplant.");
            ps::schedule_reboot(300)?;
        } else {
            println!("!! Ein Neustart ist nötig, um die Updates abzuschließen.");
        }
    }
    Ok(all_ok)
}

/// Neues Schlüsselpaar: privater Teil nur in eine neue Datei (nie auf die Konsole), öffentlicher Teil
/// zusätzlich auf die Konsole (gehört nach `update-signing-key.pub`).
#[cfg(windows)]
fn gen_signing_key(out: &std::path::Path) -> Result<bool> {
    use std::io::Write as _;
    let seed = ota::new_seed()?;
    let public = ota::encode(&ota::public_from_seed(&seed));
    std::fs::create_dir_all(out)?;
    let write_new = |name: &str, text: &str| -> Result<()> {
        let path = out.join(name);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("{} existiert schon oder ist nicht beschreibbar", path.display()))?;
        f.write_all(text.as_bytes())?;
        Ok(())
    };
    write_new("signing-key.secret.txt", &ota::encode(&seed))?;
    write_new("signing-key.pub.txt", &public)?;
    println!("Öffentlicher Schlüssel (für update-signing-key.pub): {public}");
    println!(
        "Privater Schlüssel: {} – als GitHub-Secret UPDATE_SIGNING_KEY anlegen, danach die Datei löschen.",
        out.join("signing-key.secret.txt").display()
    );
    Ok(true)
}

/// Text der Benachrichtigung nach einem unbeaufsichtigten Lauf; `None`, wenn nichts passiert ist.
#[cfg(windows)]
fn run_summary(ok: usize, failed: usize, reboot: bool, agent: Option<&str>) -> Option<String> {
    if ok + failed == 0 && agent.is_none() {
        return None;
    }
    let mut parts = Vec::new();
    if ok > 0 {
        parts.push(format!("{} installiert", text::count(ok, "Update")));
    }
    if failed > 0 {
        parts.push(format!("{failed} fehlgeschlagen"));
    }
    if let Some(v) = agent {
        parts.push(format!("Update-Agent {v} installiert"));
    }
    if reboot {
        parts.push("Bitte neu starten".into());
    }
    Some(parts.join(" · "))
}

/// Darf dieser Lauf den Agenten selbst aktualisieren? Nur der geplante Task (still, mit Adminrechten,
/// aus dem geschützten Programmordner). Die Einstellung kann es nur abschalten.
#[cfg(windows)]
fn unattended_agent_update_allowed(cfg: &Config, admin: bool, quiet: bool) -> bool {
    quiet && admin && sys::running_installed() && !cfg.disable_agent_auto_update && ota::public_key().is_some()
}

/// Neue Agent-Version ohne Rückfrage installieren (geplanter Task, hält die `WorkLock`). Die EXE wird
/// direkt in den geschützten Programmordner geladen und dort gegen das signierte Manifest geprüft.
/// Laufende Agent-Prozesse (Tray) laufen weiter und starten sich später selbst neu.
/// Gibt die installierte Version zurück; Fehler landen nur im Log.
#[cfg(windows)]
fn self_update_unattended() -> Option<String> {
    let result = (|| -> Result<Option<String>> {
        let m = ota::latest_for(selfupdate::channel() == selfupdate::Channel::Beta)?;
        if !selfupdate::is_newer(&m.version, installer::VERSION) {
            return Ok(None);
        }
        let staged = sys::install_dir().join("update-agent.new.exe");
        let _ = std::fs::remove_file(&staged);
        let installed = ota::download_exe(&m, &staged).and_then(|_| {
            let opts = installer::Options {
                keep_pid: Some(std::process::id()),
                skip_user: true,
                stop_running: false,
                ..installer::Options::current()
            };
            installer::install_from(&staged, &opts)
        });
        let _ = std::fs::remove_file(&staged);
        installed?;
        Ok(Some(m.version))
    })();
    match result {
        Ok(Some(v)) => {
            println!("Update-Agent auf Version {v} aktualisiert.");
            log(&format!("OK      Agent {} -> {v}", installer::VERSION));
            Some(v)
        }
        Ok(None) => None,
        Err(e) => {
            eprintln!("Agent-Update fehlgeschlagen: {e:#}");
            log(&format!("FEHLER  Agent-Update – {e:#}"));
            None
        }
    }
}

#[cfg(windows)]
fn exclude(action: ExcludeCmd) -> Result<bool> {
    match action {
        ExcludeCmd::Add { id } => {
            Config::modify(|cfg| {
                if !cfg.is_excluded(&id) {
                    cfg.exclude.push(id.clone());
                }
            })?;
            println!("'{id}' wird nicht mehr automatisch aktualisiert.");
        }
        ExcludeCmd::Remove { id } => {
            Config::modify(|cfg| cfg.exclude.retain(|e| !e.eq_ignore_ascii_case(&id)))?;
            println!("'{id}' wird wieder aktualisiert.");
        }
        ExcludeCmd::List => {
            let cfg = Config::load()?;
            if cfg.exclude.is_empty() {
                println!("Keine Ausschlüsse.");
            }
            for e in &cfg.exclude {
                println!("  {e}");
            }
            println!("(Konfiguration: {})", store::config_path().display());
        }
    }
    Ok(true)
}

/// Installiert den Agenten auf diesem PC. Ohne Adminrechte wird per UAC nachgefragt.
#[cfg(windows)]
fn install_self(opts: &installer::Options, launch: bool) -> Result<bool> {
    // Die Neuinstallation beendet andere Agent-Prozesse – nie während eines Update-Laufs. Den Admin-Teil
    // (`--skip-user`) startet ein Aufrufer, der die Sperre schon hält.
    let _lock = if opts.skip_user {
        None
    } else {
        Some(sys::WorkLock::try_acquire().context(sys::BUSY_ELSEWHERE)?)
    };
    if ps::is_admin() {
        let dst = installer::install(opts)?;
        println!("Installiert: {} (Version {})", dst.display(), installer::VERSION);
    } else {
        println!("Administratorrechte werden angefordert …");
        // Admin-Teil ohne Benutzerbezogenes – den Autostart setzen wir hier als der eigentliche Benutzer.
        let elevated = installer::Options {
            skip_user: true,
            ..opts.clone()
        };
        let code = installer::run_elevated(&elevated.to_args())?;
        if code != 0 {
            bail!("Installation fehlgeschlagen (Code {code}) – Details mit 'update-agent log'.");
        }
        opts.apply_user_parts()
            .context("Autostart konnte nicht eingerichtet werden")?;
        println!(
            "Installiert: {} (Version {})",
            sys::installed_exe().display(),
            installer::VERSION
        );
    }
    if opts.autostart {
        println!("  • startet mit Windows im Infobereich");
    }
    if let Some((t, d)) = &opts.schedule {
        println!(
            "  • installiert Updates automatisch {} um {t}",
            d.as_deref().unwrap_or("täglich")
        );
    }
    if launch {
        installer::launch_installed()?;
        installer::welcome_toast();
    }
    Ok(true)
}

/// Entfernt den Agenten von diesem PC.
#[cfg(windows)]
fn uninstall(quiet: bool, purge: bool, keep_pid: Option<u32>, skip_user: bool) -> Result<bool> {
    if installer::installed_version().is_none() && !quiet {
        println!("Update-Agent ist auf diesem PC nicht installiert.");
        return Ok(true);
    }
    if !quiet && !confirm("Update-Agent wirklich von diesem PC entfernen?")? {
        println!("Abgebrochen.");
        return Ok(true);
    }
    // Wie bei install-self: den Admin-Teil (`--skip-user`) startet ein Aufrufer, der die Sperre hält.
    let _lock = if skip_user {
        None
    } else {
        Some(sys::WorkLock::try_acquire().context(sys::BUSY_ELSEWHERE)?)
    };
    if ps::is_admin() {
        installer::uninstall(purge, keep_pid, !skip_user)?;
    } else {
        println!("Administratorrechte werden angefordert …");
        // Admin-Teil nur für das Rechnerweite; Benutzerbezogenes danach hier als eigentlicher Benutzer.
        let mut args = vec![
            "uninstall".to_string(),
            "--quiet".to_string(),
            "--skip-user".to_string(),
        ];
        if purge {
            args.push("--purge".into());
        }
        let code = installer::run_elevated(&args)?;
        let user_errors = installer::remove_user_parts(purge);
        if code != 0 {
            bail!("Deinstallation unvollständig (Code {code}) – Details mit 'update-agent log'.");
        }
        if !user_errors.is_empty() {
            bail!("Deinstallation unvollständig – {}", user_errors.join("; "));
        }
    }
    println!(
        "Update-Agent wurde entfernt{}.",
        if purge { " (inkl. Konfiguration und Log)" } else { "" }
    );
    Ok(true)
}

/// Paket-Beschreibung für gezielte Befehle (installierte Version ist hier egal).
#[cfg(windows)]
fn package(id: &str, choco: bool) -> apps::Upgrade {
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

#[cfg(windows)]
fn confirm(question: &str) -> Result<bool> {
    print!("{question} [j/N] ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "j" | "ja" | "y" | "yes"))
}

#[cfg(windows)]
fn validate_time(t: &str) -> Result<()> {
    let b = t.as_bytes();
    let ok = b.len() == 5
        && b[2] == b':'
        && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
        && t[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && t[3..].parse::<u8>().is_ok_and(|m| m < 60);
    if !ok {
        bail!("Ungültige Uhrzeit '{t}' – Format HH:MM, z. B. 03:00");
    }
    Ok(())
}

#[cfg(windows)]
fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}

/// Agent-Update prüfen und (ohne `check_only`) installieren.
#[cfg(windows)]
fn self_update(check_only: bool) -> Result<bool> {
    use selfupdate::Check;
    if !sys::running_installed() {
        println!(
            "Selbst-Update nur für die installierte Version ({}).",
            sys::installed_exe().display()
        );
        return Ok(true);
    }
    match selfupdate::check() {
        Check::UpToDate => println!("Aktuell (Version {}).", installer::VERSION),
        Check::NotConfigured => println!("{}", ota::NOT_CONFIGURED),
        Check::Failed(e) => bail!("Agent-Update konnte nicht geprüft werden: {e}"),
        Check::Available(r) if check_only => {
            println!(
                "Neue Version {} verfügbar (installiert: {}) – installieren mit: update-agent self-update",
                r.version,
                installer::VERSION
            );
        }
        Check::Available(r) => {
            // Die Neuinstallation beendet andere Agent-Prozesse – nie während einer laufenden Installation.
            let Some(_lock) = sys::WorkLock::try_acquire() else {
                bail!(sys::BUSY_ELSEWHERE);
            };
            println!("Lade Version {} …", r.version);
            let exe = selfupdate::download(&r)?;
            println!("Signatur und Prüfsumme stimmen. Administratorrechte werden angefordert …");
            selfupdate::install(&exe)?;
            log(&format!("Agent aktualisiert: {} -> {}", installer::VERSION, r.version));
            println!("Update-Agent wurde auf Version {} aktualisiert.", r.version);
        }
    }
    Ok(true)
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    #[test]
    fn run_summary_names_results() {
        assert_eq!(run_summary(0, 0, false, None), None);
        assert_eq!(run_summary(3, 0, false, None).as_deref(), Some("3 Updates installiert"));
        assert_eq!(run_summary(1, 0, false, None).as_deref(), Some("1 Update installiert"));
        assert_eq!(
            run_summary(2, 1, true, None).as_deref(),
            Some("2 Updates installiert · 1 fehlgeschlagen · Bitte neu starten")
        );
        assert_eq!(
            run_summary(0, 0, false, Some("0.5.1")).as_deref(),
            Some("Update-Agent 0.5.1 installiert")
        );
        assert_eq!(
            run_summary(2, 0, false, Some("0.5.1")).as_deref(),
            Some("2 Updates installiert · Update-Agent 0.5.1 installiert")
        );
    }

    #[test]
    fn validate_time_is_strict() {
        assert!(validate_time("03:00").is_ok());
        assert!(validate_time("23:59").is_ok());
        for bad in ["3:00", "+3:00", "24:00", "03:60", "0300", "03:0a", ""] {
            assert!(validate_time(bad).is_err(), "{bad}");
        }
    }
}
