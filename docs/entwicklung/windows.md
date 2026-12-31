# Architektur: Windows

Windows ist die Hauptplattform (Win32-FFI, Registry, PowerShell, schtasks). Alle Windows-Module liegen in `src/win/`, das `main.rs` nur unter `#[cfg(windows)]` einbindet; Gemeinsames mit Linux liegt in `src/kern/`. Windows-only-Abhängigkeiten stehen unter `[target.'cfg(windows)'.dependencies]`.

Selbst-Update: `selbst-update.md`.

**Einstieg:** `win/cli.rs` definiert alle Subcommands (`main.rs` wählt nur die Plattform); ohne Befehl → `gui::run`. Exit-Codes: `0` ok, `1` einzelne Updates fehlgeschlagen (`Ok(false)`), `2` Fehler (`Err`).

**Paketquellen:** `winget.rs`, `choco.rs`, `office.rs`, `winupdate.rs` kapseln je ein externes Tool. `apps.rs` vereint winget + Chocolatey zu einer Liste von `Upgrade`s (`Source`-Enum), entfernt Duplikate (`same_package`, Heuristik – Chocolatey gewinnt) und wendet die Ausschlussliste aus der Config an. winget hat keine maschinenlesbare Ausgabe: die Tabelle wird über Spaltenpositionen geparst. Windows Update läuft über die COM-API per PowerShell-Skript mit JSON-Ausgabe (`ps.rs`).

**Ergebnis einer Installation:** `apps::Installed { Done, RebootRequired }`; ein Fehlschlag ist immer ein `Err` mit lesbarem Grund (winget: `winget error --input <code>` liefert die offizielle, lokalisierte Beschreibung; Chocolatey: letzte `ERROR:`-Zeile). Neustart-Codes zählen als Erfolg. In der GUI hält `Shared::note_install_reboot` einen vom Installer verlangten Neustart fest, auch wenn die Registry nichts meldet.

**Rechtetrennung (`elevated.rs`):** Die GUI läuft ohne Admin. Für Chocolatey/Windows Update startet sie die eigene EXE per UAC mit dem internen Befehl `elevated-install --choco <id[=version]> --windows --result <json>`; das Ergebnis kommt als JSON-Datei (`Report`) zurück. Der elevated Prozess aktualisiert nur Chocolatey-Pakete, die eine frische `choco outdated`-Abfrage bestätigt.

**GUI (`gui.rs`, `gui/pages.rs`):** Zustand liegt in `State = Arc<Mutex<Shared>>`. Arbeit läuft in Hintergrund-Threads über `start_job`, das atomar `busy` prüft/setzt (es läuft immer nur ein Job), Panics abfängt und danach `ctx.request_repaint()` aufruft. Einzelinstanz über einen benannten Mutex; ein zweiter Start holt das bestehende Fenster nach vorn. Fenster schließen = Verstecken in den Tray (`tray.rs`), dort Hintergrundsuche nach `kern::suche::Regeln` im Minutentakt. Bei `gui --tray` entscheidet `show_on_start` über die Sichtbarkeit. Lade-Symbole nur über `gui::spinner` (4 Bilder/s), nie `egui::Spinner` (zeichnet ununterbrochen, kostet Akku). `pages.rs` enthält Navigation/Seiten und den Installations-Dialog.

**Tray (`tray.rs`):** muda ruft den Menü-Handler auf, während der angeklickte Eintrag ausgeliehen ist – im Handler das Menü nie ändern oder verwerfen (sonst Abbruch ohne Unwind). Aktionen werden in `PENDING` vorgemerkt und per `timer::once` danach ausgeführt.

**Installation (`installer.rs`):** Die EXE installiert sich selbst (`install-self`) nach Program Files inkl. Apps-&-Features-Eintrag, Startmenü, optional Autostart (`autostart.rs`, HKCU Run → `gui --tray`) und Task. Eine laufende alte Instanz wird beendet und ersetzt.
- **Rechnerweit vs. Benutzer:** Der Admin-Teil (`install-self`/`uninstall` per UAC) fasst mit `--skip-user` nur Rechnerweites an (Program Files, HKLM, Startmenü in ProgramData, Task). Autostart (HKCU), Benachrichtigungs-ID (HKCU) und Profilordner erledigt der **aufrufende Prozess ohne Adminrechte** (`Options::apply_user_parts`, `remove_user_parts`) – bestätigt jemand UAC mit einem anderen Admin-Konto, landete es sonst in dessen Profil.
- **Deinstallation** führt alle Schritte aus (`run_all_steps`), auch wenn einer scheitert, und meldet am Ende „unvollständig – …“. Bei laufender EXE entfernt `deferred_delete_command` nur die bekannten Programmdateien (bis zu 30 Versuche). Keine rekursive Löschung im Installationsordner. `--purge` löscht nur die bekannten Dateien des aufrufenden Kontos. `cmd.exe`-Argumente immer per `raw_arg` übergeben – Rust macht aus `"` sonst `\"`, was cmd nicht versteht.
- Die Abschiedsmeldung nach der Deinstallation nutzt `notify::farewell` (Absender PowerShell) – `notify::toast` würde die gerade gelöschte App-ID neu registrieren.

**Persistenz** liegt unter `Program Files\UpdateAgent`. Der Installer erstellt mit `datenordner.ps1` geschützte Unterordner für vorhandene Profile. Nur der jeweilige Benutzer, Administratoren und SYSTEM erhalten Zugriff auf die Dateien im Ordner `Daten\<SID>`. Die SID kommt aus dem Prozesstoken. Der Task darf ausschließlich die installierte EXE starten. `system.json` liegt außerhalb der Benutzerordner. `ablage.rs` übernimmt bekannte AppData-Dateien ohne Überschreiben. Der Fallback für portable Kopien und noch nicht eingerichtete Konten bleibt AppData.

`store.rs` trennt Einstellungen (`config.json`) von Laufzeitdaten (`state.json`). Eine kurzlebige Sperrdatei schützt das Lesen und Ändern über Prozessgrenzen hinweg. `kern::konfig` schreibt JSON zunächst exklusiv in eine neue Datei und benennt sie nach erfolgreichem Schreiben um. Bei unbekannter Schemaversion die Datei erhalten. Logrotation ab 1 MB nach `.log.1`.

**Windows Update (`winupdate.rs`):** Suche über COM (`IsInstalled=0 and IsHidden=0`); optionale Updates (`BrowseOnly` oder Treiber) stehen getrennt (`WinUpdate.optional`), sind nie vorausgewählt und werden nur über ihre geprüfte UpdateID (`is_update_id`) installiert (`WinChoice`, Admin-Teil `--windows-optional <GUID>`). Automatische Updates installieren nur reguläre.

**Wiederherstellungspunkt (`restore.rs`):** vor jedem Lauf mit Adminrechten (Admin-Teil, GUI als Admin, `update` als Admin/geplanter Task), abschaltbar über `disable_restore_point`; Fehler blockieren nie ein Update.

**Fehlerbericht (`report.rs`, #14):** anonyme Kennung `ua-` + 32 Hex (`state.json → report_id`, zurücksetzbar), erkannter Fehler in `state.json → pending_problem` (Panic-Hook, `Err` in `main`, fehlgeschlagene Suche/Updates). `redact` ersetzt Benutzername, PC-Name und Profilpfad durch Platzhalter; `issue_url` baut ein vorausgefülltes GitHub-Issue (max. 7000 Zeichen, älteste Log-Zeilen fallen weg). Das ist der Weg für Builds ohne Berichtsserver. Mit `REPORT_PROJECT_REF` sendet der Agent erst nach Bestätigung an die [Supabase-Funktion](berichte.md).

**Programminfo (`icon.rs`, `build.rs`):** Symbol, VERSIONINFO-Ressource und Manifest (`asInvoker`, Windows 10/11, lange Pfade) werden ohne Zusatzwerkzeuge in `build.rs` erzeugt (Task-Manager/Explorer zeigen „Update-Agent“, Herausgeber, Version). CI startet die gebaute EXE einmal mit `--version`; ein fehlerhaftes Manifest würde sie am Start hindern.

**Benachrichtigungen (`notify.rs`):** Toasts über PowerShell mit eigener App-ID (`HKCU\Software\Classes\AppUserModelId\UpdateAgent`, Absender „Update-Agent“ mit Symbol).

**Debug-Build (`debug.rs`, Feature `debug-tools`):** nur über `.github/workflows/debug-build.yml` (manuell, Artefakt, nie Release): ausführliches Protokoll `update-agent-debug.log`, Diagnosefenster mit F12, Version mit „+debug“. Hooks über `debug::trace(|| …)` kosten im normalen Build nichts.

## Oberfläche und Automatisierung ab 0.5.0

`engine.rs` bündelt die Quellenwahl und die Paketaufträge für Kommandozeile, Tray und Fenster. `regeln.rs` prüft die Bedingungen bei `update --quiet`. Versionssperren gelten auch für gezielte Installationen. Die Aufgabenplanung liefert über `zeitplan.ps1` die lokalen Ausführungszeiten. Benutzerdefinierte Trigger werden nicht als normale Uhrzeiten übernommen. Die Warteschlange zeigt die Auswahl der aktuellen Sitzung.
