# Verbesserungswelle 1 – Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Verständliche Fehlergründe bei Programm-Updates, ein Wiederherstellungspunkt vor Admin-Updates und ein Selbst-Update des Agenten über die GitHub CLI.

**Architecture:** Ein neuer Ergebnistyp `apps::Installed` ersetzt `Result<bool>` in den Paketquellen; Fehlschläge werden `Err` mit lesbarem Grund (winget erklärt seine Codes selbst über `winget error`). Zwei neue Module: `restore.rs` (Checkpoint-Computer) und `selfupdate.rs` (gh release view/download, SHA256, Neuinstallation per UAC). Oberfläche, Tray und CLI nutzen die bestehenden Wege (Tooltip, Verlauf, Log, Toast).

**Tech Stack:** Rust 2021, egui/eframe 0.31, clap 4, serde_json, PowerShell 5.1, winget ≥ 1.30, GitHub CLI.

**Spec:** `docs/superpowers/specs/2026-12-16-verbesserungswelle-design.md`

## Global Constraints

- Externe Programme nur über feste Pfade und `sys::output`/`sys::status` (Zeitlimit) – nie über PATH oder Shell.
- Texte, Kommentare, Log auf Deutsch. Formatierung `cargo fmt` (max_width 120), Clippy ohne Warnungen.
- Keine neuen Crates.
- Ein fehlgeschlagener Wiederherstellungspunkt blockiert nie ein Update. Kein Wiederherstellungspunkt löst eine zusätzliche UAC-Abfrage aus.
- Selbst-Update installiert nie automatisch, nur auf Klick/Befehl. gh läuft nie mit Adminrechten.
- Repo für Releases: `dytonpictures/update-agent`; Assets `update-agent.exe`, `update-agent.exe.sha256` (Format `<hash>  update-agent.exe`, siehe build.yml).
- Kein Git-Repository im Arbeitsordner: „Commit“-Schritte entfallen; stattdessen nach jeder Aufgabe `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.

## Review Focus

- winget-Exit-Code ist negativ (`i32`) – Umwandlung nach `u32`/Hex muss `-1978335189` → `0x8A15002B` ergeben (Test in Task 1).
- `winget error` selbst scheitert oder liefert Unerwartetes → Rückfall „winget-Fehlercode 0x…“, kein Panic (Test in Task 1).
- Alter Admin-Report ohne neues Feld `reboot` (Agent-Versionen gemischt während des Updates) muss weiter lesbar sein (Test in Task 3).
- `gh release view` liefert Draft/Prerelease oder Tag ohne `v` → kein Update angeboten bzw. Tag korrekt verglichen (Tests in Task 5).
- Prüfsummen-Datei mit Großbuchstaben, BOM oder ohne Dateinamen → trotzdem korrekt gelesen; falscher Hash → Abbruch und Datei gelöscht (Tests in Task 5).

---

### Task 1: winget – Ergebnis und Fehlergrund

**Files:**
- Modify: `src/apps.rs` (neuer Typ), `src/winget.rs`

**Interfaces:**
- Produces: `apps::Installed { Done, RebootRequired }` (`#[derive(Debug, Clone, Copy, PartialEq, Eq)]`); `winget::upgrade(id: &str, quiet: bool) -> Result<Installed>`; `winget::install_version(id, version, quiet) -> Result<Installed>`; `winget::hresult(code: i32) -> u32`; `winget::parse_error_text(text: &str) -> Option<String>`; `winget::classify(code: Option<i32>) -> Result<Installed, u32>` (Err = HRESULT des Fehlers, `None` → `Err(0)`).

- [ ] **Step 1: Failing tests in `winget.rs`**

```rust
#[test]
fn hresult_from_negative_exit_code() {
    assert_eq!(hresult(-1978335189), 0x8A15002B);
}
#[test]
fn classifies_reboot_as_success() {
    assert_eq!(classify(Some(0)), Ok(Installed::Done));
    assert_eq!(classify(Some(0x8A150109u32 as i32)), Ok(Installed::RebootRequired));
    assert_eq!(classify(Some(0x8A15010Bu32 as i32)), Ok(Installed::RebootRequired));
    assert_eq!(classify(Some(0x8A150101u32 as i32)), Err(0x8A150101));
}
#[test]
fn parses_winget_error_output() {
    let t = "0x8a150101 : APPINSTALLER_CLI_ERROR_INSTALL_PACKAGE_IN_USE\r\nDie Anwendung wird zurzeit ausgeführt. Beenden Sie die Anwendung, und versuchen Sie es noch mal.\r\n";
    assert_eq!(parse_error_text(t).as_deref(), Some("Die Anwendung wird zurzeit ausgeführt. Beenden Sie die Anwendung, und versuchen Sie es noch mal."));
    // Nicht-winget-Code: nur eine Zeile "0x00000643 / Schwerwiegender …" kommt als zwei Zeilen ohne Symbol
    assert_eq!(parse_error_text("0x00000643\nSchwerwiegender Fehler bei der Installation.\n").as_deref(), Some("Schwerwiegender Fehler bei der Installation."));
    assert_eq!(parse_error_text(""), None);
    assert_eq!(parse_error_text("0x8a150101 : SYMBOL\n"), None);
}
```

- [ ] **Step 2:** `cargo test winget::` → FAIL (Funktionen fehlen).
- [ ] **Step 3: Implementieren.** `parse_error_text`: `\r`-Segmente wie in `parse_table` behandeln, erste nicht-leere Zeile (Code/Symbol) überspringen, nächste nicht-leere Zeile getrimmt zurückgeben. `describe(code: u32) -> String` (privat): `captured(&["error", "--input", &format!("0x{code:08X}")], QUERY_TIMEOUT)` → `parse_error_text` → `"{text} (0x{code:08X})"`, sonst `"winget-Fehlercode 0x{code:08X}"`. `install_run` gibt `Result<Installed>` zurück: `classify(status.code())`, bei `Err(c)` → `bail!(describe(c))`.
- [ ] **Step 4:** `cargo test winget::` → PASS. Compiler-Fehler in `apps.rs` werden in Task 3 behoben – bis dahin `apps::upgrade`/`install_version` vorübergehend mit `.map(|_| true)` überbrücken.

### Task 2: Chocolatey – Ergebnis und Fehlergrund

**Files:** Modify: `src/choco.rs`

**Interfaces:**
- Consumes: `apps::Installed`
- Produces: `choco::upgrade(exe, id, quiet) -> Result<Installed>`, `choco::install_version(exe, id, version, quiet) -> Result<Installed>`; `choco::outcome(code: Option<i32>, output: &str) -> Result<Installed>`; `choco::last_error_line(text: &str) -> Option<String>`.

- [ ] **Step 1: Failing tests**

```rust
#[test]
fn choco_outcomes() {
    assert_eq!(outcome(Some(0), "").unwrap(), Installed::Done);
    assert_eq!(outcome(Some(3010), "").unwrap(), Installed::RebootRequired);
    assert_eq!(outcome(Some(1641), "").unwrap(), Installed::RebootRequired);
    let e = outcome(Some(1), "Upgrading vlc\nERROR: Running [\"vlc.exe\"] was not successful. Exit code was '1603'.\nChocolatey upgraded 0/1 packages.\n").unwrap_err();
    assert_eq!(e.to_string(), "Running [\"vlc.exe\"] was not successful. Exit code was '1603'.");
    assert_eq!(outcome(Some(1), "").unwrap_err().to_string(), "Chocolatey-Fehlercode 1");
    assert_eq!(outcome(None, "").unwrap_err().to_string(), "Chocolatey wurde abgebrochen (kein Exit-Code)");
}
```

- [ ] **Step 2:** `cargo test choco::` → FAIL.
- [ ] **Step 3:** `run` gibt `(Option<i32>, String)` zurück (im stillen Modus stdout, sonst leer). `last_error_line`: letzte Zeile, die mit `ERROR:` beginnt, Präfix entfernt, getrimmt. `succeeded` entfällt.
- [ ] **Step 4:** `cargo test choco::` → PASS.

### Task 3: Ergebnis durchreichen (apps, Office, Oberfläche, CLI, Admin-Teil)

**Files:** Modify: `src/apps.rs`, `src/elevated.rs`, `src/gui.rs`, `src/main.rs`

**Interfaces:**
- Consumes: Task 1 + 2.
- Produces: `apps::upgrade(u, quiet) -> Result<Installed>`, `apps::install_version(u, version, quiet) -> Result<Installed>` (Office: `Ok(true)` → `Done`, `Ok(false)` → `bail!("Office hat die Zielversion nicht erreicht")`); `elevated::ItemResult { id, ok, error, #[serde(default)] reboot: bool }`; `gui::finish_row(g, i, up, to, result: Result<Installed, String>)`.

- [ ] **Step 1: Failing test in `elevated.rs`**

```rust
#[test]
fn reads_report_without_reboot_field() {
    let r: Report = serde_json::from_str(r#"{"items":[{"id":"vlc","ok":true,"error":null}],"windows":null,"windows_error":null}"#).unwrap();
    assert!(r.items[0].ok && !r.items[0].reboot);
}
```

- [ ] **Step 2:** `cargo test elevated::` → FAIL (Feld fehlt).
- [ ] **Step 3:** Feld ergänzen; in `elevated::run` `Ok(Installed::RebootRequired)` → `ok: true, reboot: true`, `Err(e)` → `error: Some(format!("{e:#}"))` (der generische Text „Der Installer hat einen Fehler gemeldet.“ entfällt überall). `finish_row`: `RebootRequired` → Zeile OK, `g.reboot_pending = true`, Verlauf-Zusatz „ – Neustart nötig“. `upgrade_row` und `run_elevated_part` bauen das `Result` aus ihrem Ergebnis bzw. `ItemResult`. `main.rs`: Update-Schleife und `Cmd::Install` geben den Grund aus (`eprintln!("   Update von {} fehlgeschlagen: {e:#}")`, Log `FEHLER  [src] id a -> b – {e:#}`), bei `RebootRequired` „   Neustart nötig, um abzuschließen.“ und `log` mit Zusatz „(Neustart nötig)“.
- [ ] **Step 4:** Volle Prüfung (Global Constraints) → grün; `grep -rn "Der Installer hat einen Fehler gemeldet" src` → keine Treffer.

### Task 4: Wiederherstellungspunkt

**Files:**
- Create: `src/restore.rs`
- Modify: `src/main.rs` (mod + Aufruf), `src/elevated.rs`, `src/store.rs`, `src/gui/pages.rs`, `README.md`

**Interfaces:**
- Produces: `restore::Outcome { Created, Skipped, Failed(String) }`; `restore::parse_result(stdout: &str) -> Outcome`; `restore::create(description: &str) -> Outcome`; `restore::before_updates(cfg: &Config)` (prüft `cfg.disable_restore_point`, ruft `create("Update-Agent: vor Updates")`, schreibt das Ergebnis mit `store::log`); `Config.disable_restore_point: bool` (`#[serde(default)]`).

- [ ] **Step 1: Failing tests in `restore.rs`**

```rust
#[test]
fn parses_restore_results() {
    assert_eq!(parse_result("CREATED"), Outcome::Created);
    assert_eq!(parse_result("SKIPPED\r\n"), Outcome::Skipped);
    assert!(matches!(parse_result(""), Outcome::Failed(_)));
}
```

- [ ] **Step 2:** `cargo test restore::` → FAIL.
- [ ] **Step 3:** `create`: `ps::run_timeout` (10 × `sys::MINUTE`) mit
  `Checkpoint-Computer -Description '<desc>' -RestorePointType MODIFY_SETTINGS -WarningVariable w -WarningAction SilentlyContinue; if ($w) { 'SKIPPED' } else { 'CREATED' }` (Beschreibung mit `'`→`''` escapen); PowerShell-Fehler → `Failed(format!("{e:#}"))`. Log-Texte: „Wiederherstellungspunkt angelegt.“ / „Wiederherstellungspunkt übersprungen (Windows legt höchstens einen pro 24 Stunden an).“ / „Wiederherstellungspunkt nicht möglich: {grund} – Updates laufen trotzdem.“ Aufrufe: `elevated::run` vor der ersten Installation (nur wenn `choco_specs` nicht leer oder `windows`); `main::update` nach dem Erwerb der `WorkLock`, wenn `admin` und es etwas zu installieren gibt. Einstellung als Checkbox „Vor Updates mit Adminrechten einen Wiederherstellungspunkt anlegen“ auf der Seite *Allgemein* (Muster der vorhandenen Checkbox „Benachrichtigungen“, gespeichert über `Config::modify`, invertiert zu `disable_restore_point`). README: Funktionen-Tabelle + Konfigurations-Tabelle.
- [ ] **Step 4:** Volle Prüfung → grün.
- [ ] **Step 5 (manuell, Admin-Terminal):** `update-agent update --apps -y` auf einem PC mit Chocolatey bzw. `update-agent update --windows -y` → im Log steht eine der drei Meldungen vor den Updates.

### Task 5: Selbst-Update – Kern

**Files:**
- Create: `src/selfupdate.rs`
- Modify: `src/installer.rs`

**Interfaces:**
- Consumes: `apps::compare_versions`, `installer::VERSION`, `sys::output`, `ps::run`.
- Produces:
  - `pub const REPO: &str = "dytonpictures/update-agent";`
  - `pub struct Release { pub tag: String, pub version: String }`
  - `pub enum Check { UpToDate, Available(Release), GhMissing, NotLoggedIn, Failed(String) }`
  - `pub fn gh_exe() -> Option<PathBuf>` (nur `%ProgramFiles%\GitHub CLI\gh.exe`, über `sys::program_files()`)
  - `pub fn parse_release(json: &str) -> Option<Release>` (None bei Draft/Prerelease/fehlendem Tag; `version` = Tag ohne führendes `v`)
  - `pub fn is_newer(candidate: &str, current: &str) -> bool`
  - `pub fn parse_sha256(text: &str) -> Option<String>` (64 Hex-Zeichen, kleingeschrieben; BOM/Leerraum/Dateiname egal)
  - `pub fn check() -> Check`
  - `pub fn download(r: &Release) -> Result<PathBuf>` (geprüfte EXE in frischem Ordner `%TEMP%\update-agent-selfupdate-<pid>`)
  - `installer::Options::current() -> Options` (Autostart = `autostart::is_enabled()`, Startmenü = Verknüpfung existiert, `schedule: None`)
  - `installer::run_elevated_exe(exe: &Path, args: &[String]) -> Result<i32>` (`run_elevated` ruft dies mit `current_exe()` auf)
  - `pub fn install(downloaded: &Path) -> Result<()>` (`run_elevated_exe(downloaded, &Options::current().to_args())`, Code ≠ 0 → Fehler)

- [ ] **Step 1: Failing tests**

```rust
#[test]
fn parses_release_json() {
    let r = parse_release(r#"{"tagName":"v0.4.0","isDraft":false,"isPrerelease":false}"#).unwrap();
    assert_eq!((r.tag.as_str(), r.version.as_str()), ("v0.4.0", "0.4.0"));
    assert!(parse_release(r#"{"tagName":"v0.4.0","isDraft":true,"isPrerelease":false}"#).is_none());
    assert!(parse_release(r#"{"tagName":"v0.5.0-rc1","isDraft":false,"isPrerelease":true}"#).is_none());
    assert_eq!(parse_release(r#"{"tagName":"0.4.0","isDraft":false,"isPrerelease":false}"#).unwrap().version, "0.4.0");
    assert!(parse_release("not json").is_none());
}
#[test]
fn compares_versions_for_update() {
    assert!(is_newer("0.4.0", "0.3.0"));
    assert!(is_newer("0.10.0", "0.9.1"));
    assert!(!is_newer("0.3.0", "0.3.0"));
    assert!(!is_newer("0.2.9", "0.3.0"));
}
#[test]
fn parses_checksum_file() {
    let h = "a".repeat(64);
    assert_eq!(parse_sha256(&format!("{h}  update-agent.exe")).as_deref(), Some(h.as_str()));
    assert_eq!(parse_sha256(&format!("\u{feff}{}\r\n", h.to_uppercase())).as_deref(), Some(h.as_str()));
    assert_eq!(parse_sha256("zz  update-agent.exe"), None);
}
```

- [ ] **Step 2:** `cargo test selfupdate::` → FAIL.
- [ ] **Step 3:** Implementieren. gh-Aufrufe mit `CREATE_NO_WINDOW` und Umgebungsvariable `GH_PROMPT_DISABLED=1` über `sys::output` (Zeitlimit Abfrage 2 Min., Download 10 Min.). `check`: gh fehlt → `GhMissing`; Exit ≠ 0 und stderr enthält `gh auth login` → `NotLoggedIn`; sonst Fehler → `Failed(stderr)`. `download`: Ordner leeren/anlegen, `gh release download <tag> --repo REPO --pattern update-agent.exe* --dir <ordner> --clobber`, Hash per `ps::run("(Get-FileHash -LiteralPath '<pfad>' -Algorithm SHA256).Hash")` (kleinschreiben), Vergleich mit `parse_sha256`; Abweichung → Ordner löschen, `bail!("Prüfsumme stimmt nicht – Update verworfen.")`.
- [ ] **Step 4:** `cargo test selfupdate::` → PASS; volle Prüfung grün.

### Task 5b: Tray-Absturz beheben (Voraussetzung für Task 6)

**Files:** Modify: `src/tray.rs` (ggf. `src/gui.rs`)

- [ ] **Step 1: Nachstellen.** Wegwerf-Programm im Scratchpad mit derselben `tray-icon`-Version (0.21 / muda 0.17.2): Menü per Code öffnen, während ein Thread-Timer das Menü ändert. Erwartet: derselbe Panic `RefCell already borrowed` (muda `platform_impl/windows/mod.rs:122`).
- [ ] **Step 2: Ursache eingrenzen** (superpowers:systematic-debugging) – welche Menü-Operation während des offenen Menüs löst es aus.
- [ ] **Step 3: Beheben**, sodass Menüänderungen nie während eines offenen Menüs bzw. innerhalb eines muda-Ereignisses passieren; das Wegwerf-Programm läuft danach ohne Panic.
- [ ] **Step 4:** Volle Prüfung grün.

### Task 6: Selbst-Update – Bedienung

**Files:** Modify: `src/main.rs`, `src/gui.rs`, `src/gui/pages.rs`

**Interfaces:**
- Consumes: Task 5.
- Produces: CLI `update-agent self-update [--check]`; `Shared.agent_update: Option<selfupdate::Release>`, `Shared.agent_update_note: Option<String>` (Hinweis bei gh fehlt/nicht angemeldet), `Shared.notified_agent_version: Option<String>`.

- [ ] **Step 1: CLI.** `--check`: gibt „Aktuell (Version X)“, „Neue Version Y verfügbar – installieren mit: update-agent self-update“ oder den gh-Hinweis aus. Ohne `--check`: herunterladen, prüfen, `install`, danach `installer::launch_installed()` nur wenn die Oberfläche lief – im CLI nicht. Nur anbieten, wenn `sys::running_installed()`; sonst „Selbst-Update nur für die installierte Version (C:\Program Files\UpdateAgent).“ gh-Hinweistext (für CLI und GUI gemeinsam, als `selfupdate::GH_HINT`): „Für Agent-Updates die GitHub CLI installieren und anmelden: winget install --id GitHub.cli -e, danach gh auth login“.
- [ ] **Step 2: Oberfläche.** Bei jeder Suche (`search`) zusätzlich `selfupdate::check()` ausführen, wenn `sys::running_installed()`; Ergebnis in `Shared` ablegen, Fehler nur einmal pro Programmstart in den Verlauf. *Einstellungen → Info*: Zeile „Agent-Update“ mit Status und Schaltfläche *Jetzt aktualisieren* (Job über `start_job`: `download` → `install` → `relaunch_installed = true`, wie nach „Installierte Version ersetzen“). Übersicht: Hinweisbalken (bestehende `hint`-Funktion mit Knopf) „Neue Agent-Version Y verfügbar“ + *Aktualisieren*.
- [ ] **Step 3: Tray.** Im bestehenden Benachrichtigungsweg einmal pro Version `notify::toast("Neue Update-Agent-Version", "Version Y ist verfügbar – im Fenster unter Einstellungen → Info aktualisieren.")`, gesteuert über `notified_agent_version`.
- [ ] **Step 3b: Tray-Menü und -Symbol.** Neuer Eintrag „Agent auf Version X aktualisieren“ (Action `UpdateAgent`, nur aktiv bei `Shared.agent_update = Some`), gleicher Job wie die Schaltfläche. Orange Punkt auch bei `agent_update`; Tooltip-Zusatz „· Agent-Update X“.
- [ ] **Step 3c: Rückmeldung nach dem Update.** `store::last_version_path()` = `%LOCALAPPDATA%\update-agent\last-version.txt`; reine Funktion `store::version_change(previous: Option<&str>, current: &str) -> Option<String>` (Some(vorherige) nur, wenn vorher vorhanden und älter). Test:
  ```rust
  #[test]
  fn detects_version_change() {
      assert_eq!(version_change(None, "0.4.0"), None);
      assert_eq!(version_change(Some("0.4.0"), "0.4.0"), None);
      assert_eq!(version_change(Some("0.3.0\r\n"), "0.4.0").as_deref(), Some("0.3.0"));
      assert_eq!(version_change(Some("0.5.0"), "0.4.0"), None); // Downgrade: keine Erfolgsmeldung
  }
  ```
  Beim GUI-Start: Meldung „Update-Agent wurde von A auf B aktualisiert.“ in Verlauf + Hinweisbalken (schließbar) + Toast, danach Datei schreiben. „Was ist neu“: im Hintergrund `gh release view v<B> --repo REPO --json body` → unter *Info* anzeigen (fehlt gh: Abschnitt weglassen).
- [ ] **Step 3d: Version sichtbar** in der Statuszeile der Übersicht („Update-Agent <VERSION>“), nicht im Fenstertitel.
- [ ] **Step 4:** Volle Prüfung grün. Manuell: `update-agent self-update --check` auf diesem PC (gh nicht installiert) → gh-Hinweis, Exit-Code 0.

### Task 7: Dokumentation

**Files:** Modify: `README.md`, `CLAUDE.md`

- [ ] **Step 1:** README: Funktionen-Tabelle (Fehlergründe, Wiederherstellungspunkt, Agent-Update), Kommandozeile (`self-update`), Konfiguration (`disable_restore_point`), Abschnitt „Auf andere PCs verteilen“ um „Danach aktualisiert sich der Agent selbst (Einstellungen → Info)“ ergänzen, Projektstruktur um `elevated.rs`, `restore.rs`, `selfupdate.rs`.
- [ ] **Step 2:** CLAUDE.md: Architektur um `restore.rs`/`selfupdate.rs` und den Ergebnistyp `apps::Installed` ergänzen.
- [ ] **Step 3:** Volle Prüfung + `cargo build --release` grün.
