# OTA-Selbst-Update Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Der Agent aktualisiert sich ohne GitHub CLI aus einem öffentlichen Release-Repo. Jede Version ist mit Ed25519 signiert, der geplante Task installiert sie automatisch.

**Architecture:** Neues Modul `src/ota.rs` mit reinen Funktionen (Manifest, Signatur, URLs, curl-Argumente) und dünnen Hüllen für den Download per `curl.exe`. `selfupdate.rs` nutzt `ota` statt `gh`. `main.rs` bekommt versteckte Befehle für die CI und den Selbst-Update-Schritt am Ende von `update --quiet`. Die Oberfläche startet sich neu, wenn eine neuere Version installiert ist.

**Tech Stack:** Rust 2021, `ed25519-dalek` 2, `sha2` 0.10, `getrandom` 0.2, `base64` (vorhanden), `serde_json` (vorhanden), `curl.exe` aus System32, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-17-ota-selbst-update-design.md`

## Global Constraints

- Öffentliches Repo: `dytonpictures/update-agent-releases`. Manifest-URL `https://github.com/dytonpictures/update-agent-releases/releases/latest/download/manifest.json`, Signatur `…/manifest.sig`, EXE `https://github.com/dytonpictures/update-agent-releases/releases/download/v<version>/update-agent.exe`.
- Manifest-Felder genau: `product` = `"update-agent"`, `version`, `notes`, `files`: Liste von `{arch, file, sha256 (64 hex, klein), size (u64)}`. Erlaubte Paare: `x64 → update-agent.exe`, `arm64 → update-agent-arm64.exe`.
- EXE-URL: `…/releases/download/v<version>/<file>` mit dem gewählten, erlaubten `file`.
- Native Architektur über `IsWow64Process2`: `0xAA64` → arm64, `0x8664` → x64.
- Signatur: Ed25519 über die exakten Bytes von `manifest.json`, als Base64 (Standard-Alphabet) in `manifest.sig`. Secret-Seed: Base64 der 32 Byte in Umgebungsvariable `UPDATE_SIGNING_KEY`.
- Öffentlicher Schlüssel: Datei `update-signing-key.pub` (Repo-Wurzel), Base64 der 32 Byte, per `include_str!`. Leer ⇒ OTA aus mit Meldung „Agent-Updates sind in diesem Build nicht eingerichtet.“
- curl: `sys::system_tool("curl.exe")`, erstes Argument immer `-q`, dazu `--fail --location --silent --show-error --proto =https --proto-redir =https`. Manifest/Signatur `--max-filesize 1048576`, Zeitlimit 2 min. EXE: Zeitlimit 10 min.
- Nur `is_newer(manifest.version, VERSION)` gilt als Update. Versionen mit `-` werden abgelehnt.
- Neue Crates nur mit in `deny.toml` erlaubten Lizenzen. `cargo deny check` muss grün sein.
- Nutzertexte in einfacher Sprache (CLAUDE.md), Mehrzahl über `text::count`, UAC-Hinweis über `text::confirm_uac`.
- Sicherheits-Invarianten aus CLAUDE.md: feste Pfade, Zeitlimits, `WorkLock`. Der erhöhte Task schreibt nur in `sys::install_dir()`, und aus der Config liest er nur den Abschalter.
- Version 0.5.0 in `Cargo.toml`/`Cargo.lock`, Abschnitt `## 0.5.0` im CHANGELOG.
- Prüfen nach jeder Aufgabe: `cargo fmt --check`, `cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings`. Tests laufen in der CI (Windows).

## Review Focus

- Manifest enthält ein Byte-Order-Mark oder CRLF (z. B. von PowerShell erzeugt) → die Signatur gilt für genau diese Bytes. `make-manifest` schreibt deshalb selbst UTF-8 ohne BOM. Der Test `manifest_roundtrip_bytes_exact` stellt sicher, dass sign/verify byteweise arbeiten.
- `manifest.sig` mit abschließendem Zeilenumbruch oder Leerzeichen → muss gelten (trim vor Base64). Test `sig_with_trailing_newline_ok`.
- Server liefert für `latest` eine ältere Version als installiert (Release zurückgezogen) → kein Update, keine Fehlermeldung. Test `older_manifest_is_not_update`.
- Task-Lauf, während das Tray-Symbol der alten Version läuft → Tray läuft weiter, die EXE wird nur umbenannt. Neustart erfolgt später nicht erhöht. Test `should_restart_only_when_idle_and_newer`.
- Leerer öffentlicher Schlüssel (Build ohne Einrichtung) → Prüfen meldet „nicht eingerichtet“, alles andere läuft. Test `empty_pubkey_disables_ota`.

---

### Task 1: Kern – Manifest, Signatur, Schlüssel (`src/ota.rs`)

**Files:**
- Create: `src/ota.rs`, `update-signing-key.pub` (leer)
- Modify: `Cargo.toml` (Deps), `src/main.rs` (`mod ota;`)

**Interfaces:**
- Produces:
  - `pub struct FileEntry { pub arch: String, pub file: String, pub sha256: String, pub size: u64 }`
  - `pub struct Manifest { pub product: String, pub version: String, pub notes: String, pub files: Vec<FileEntry> }` (serde Serialize/Deserialize)
  - `pub const PRODUCT: &str = "update-agent"`, `pub const FILES: [(&str, &str); 2] = [("x64", "update-agent.exe"), ("arm64", "update-agent-arm64.exe")]`
  - `pub fn native_arch() -> &'static str` (`IsWow64Process2`) und rein: `pub fn arch_name(machine: u16) -> Option<&'static str>`
  - `pub fn pick_file<'a>(m: &'a Manifest, native: &str) -> Option<&'a FileEntry>`
  - `pub fn public_key() -> Option<[u8; 32]>` (aus `include_str!("../update-signing-key.pub")`, `None` bei leer/ungültig)
  - `pub fn verify_manifest(json: &[u8], sig: &str, key: &[u8; 32]) -> anyhow::Result<Manifest>`
  - `pub fn sign(json: &[u8], seed: &[u8; 32]) -> String` (Base64)
  - `pub fn public_from_seed(seed: &[u8; 32]) -> [u8; 32]`
  - `pub fn new_seed() -> anyhow::Result<[u8; 32]>` (getrandom)
  - `pub fn make_manifest(version: &str, exes: &[(&str, &[u8])], notes: &str) -> anyhow::Result<Vec<u8>>` (Architektur → Bytes. Unbekannte Architektur ergibt einen Fehler. JSON, UTF-8 ohne BOM, kompakt)
  - `pub fn sha256_hex(bytes: &[u8]) -> String`, `pub fn file_sha256(path: &Path) -> anyhow::Result<String>` (streamend)
  - `pub fn decode_key(b64: &str) -> anyhow::Result<[u8; 32]>` (trim, Base64, genau 32 Byte)

- [ ] **Step 1: Tests schreiben** (in `src/ota.rs`, Testschlüssel aus Seed `[7u8; 32]`)
  - `roundtrip_ok`: `make_manifest("0.5.0", &[("x64", b"exe"), ("arm64", b"arm")], "Notizen")` → `sign` → `verify_manifest` liefert `version == "0.5.0"`, zwei Dateien, x64 mit `sha256 == sha256_hex(b"exe")` und `size == 3`.
  - `unknown_arch_rejected`: `make_manifest(.., &[("ia64", b"x")], ..)` gibt einen Fehler. Ein signiertes Manifest mit `{arch:"x64", file:"evil.exe"}` lehnt `verify_manifest` ab.
  - `pick_file_by_arch`: arm64 → arm64-Eintrag; arm64 ohne arm64-Eintrag → x64; x64 → x64; x64 ohne x64-Eintrag → `None`.
  - `arch_names`: `arch_name(0xAA64) == Some("arm64")`, `arch_name(0x8664) == Some("x64")`, `arch_name(0x014c) == None`.
  - `manifest_roundtrip_bytes_exact`: Ein an die JSON-Bytes angehängtes `b"\n"` lässt `verify_manifest` mit Fehler scheitern.
  - `sig_with_trailing_newline_ok`: `sign(..) + "\r\n"` wird akzeptiert.
  - `wrong_key_rejected`: Mit dem Schlüssel aus Seed `[8u8; 32]` gibt es einen Fehler.
  - `wrong_product_rejected`: Ein von Hand gebautes, korrekt signiertes JSON mit `product: "x"` gibt einen Fehler.
  - `prerelease_rejected`: Version `"0.5.0-beta"` gibt einen Fehler.
  - `bad_sha_rejected`: `sha256` mit 63 Zeichen gibt einen Fehler.
  - `garbage_sig_rejected`: `"!!!"` gibt einen Fehler, ohne Panic.
  - `decode_key_lengths`: 31/33 Byte geben einen Fehler, 32 Byte sind ok.
  - `empty_pubkey_disables_ota`: `parse_public_key("")` und `parse_public_key("  \n")` geben `None` (`public_key()` delegiert an `fn parse_public_key(&str) -> Option<[u8;32]>`).
- [ ] **Step 2:** Clippy/Build zeigt fehlende Funktionen (Tests rot in CI).
- [ ] **Step 3: Implementieren.** Deps: `ed25519-dalek = "2"` (default-features), `sha2 = "0.10"`, `getrandom = "0.2"`. Meldungen in `verify_manifest`: „Signatur ungültig“, „Manifest unlesbar“, „Manifest gehört nicht zum Update-Agent“, „Vorabversionen werden nicht installiert“, „Prüfsumme im Manifest ungültig“.
- [ ] **Step 4:** `cargo fmt --check`, Clippy (Windows-Ziel) grün. `cargo deny check` lokal, falls installiert, sonst in der CI.
- [ ] **Step 5: Commit** „OTA: Manifest und Ed25519-Signatur“

### Task 2: Laden per curl (`src/ota.rs`)

**Interfaces:**
- Consumes: Task 1.
- Produces:
  - `pub const RELEASES_REPO: &str = "dytonpictures/update-agent-releases"`
  - `pub fn latest_url(name: &str) -> String`, `pub fn version_url(version: &str, name: &str) -> String`
  - `fn curl_args(url: &str, max_bytes: u64, out: Option<&Path>) -> Vec<String>`
  - `pub fn fetch(url: &str, max_bytes: u64) -> anyhow::Result<Vec<u8>>` (stdout, Zeitlimit 2 min)
  - `pub fn download(url: &str, max_bytes: u64, to: &Path) -> anyhow::Result<()>` (`--output`, Zeitlimit 10 min)
  - `pub fn fetch_verified(manifest_url: &str, sig_url: &str) -> anyhow::Result<Manifest>` (holt beides, prüft mit `public_key()`, `None` → Fehler „Agent-Updates sind in diesem Build nicht eingerichtet.“)
  - `pub fn latest() -> anyhow::Result<Manifest>` = `fetch_verified(latest_url("manifest.json"), latest_url("manifest.sig"))`
  - `pub fn for_version(v: &str) -> anyhow::Result<Manifest>` (für „Was ist neu?“)

- [ ] **Step 1: Tests**
  - `urls`: `latest_url("manifest.json") == "https://github.com/dytonpictures/update-agent-releases/releases/latest/download/manifest.json"`, `version_url("0.5.0","update-agent.exe") == "…/releases/download/v0.5.0/update-agent.exe"`.
  - `curl_args_safe`: `args[0] == "-q"`, enthält `"--proto" ,"=https"` und `"--proto-redir", "=https"`, `"--max-filesize"` mit Wert, `--fail`. Mit `out` folgen `"--output"` und der Pfad, die URL steht zuletzt.
- [ ] **Step 2–4:** implementieren, fmt/clippy.
- [ ] **Step 5: Commit** „OTA: Laden über curl.exe mit festen, sicheren Argumenten“

### Task 3: Versteckte CI-Befehle (`src/main.rs`)

**Interfaces:**
- Consumes: Task 1.
- Produces: Subcommands (`#[command(hide = true)]`):
  - `gen-signing-key --out <dir>`: schreibt `signing-key.secret.txt` und `signing-key.pub.txt` (`create_new`, Fehler bei vorhandener Datei) und gibt nur den öffentlichen Schlüssel aus.
  - `make-manifest --exe <arch>=<path> [--exe …] --version <v> --notes <file> --out <file>`
  - `sign-manifest --in <file> --out <file>` (Seed aus Env `UPDATE_SIGNING_KEY`. Fehlt sie: Exit 2, „UPDATE_SIGNING_KEY fehlt“.)
  - `verify-manifest --in <file> --sig <file>` (mit `public_key()`, Exit 0/2)

- [ ] **Step 1–4:** implementieren (Logik steckt in Task 1 und ist dort getestet), fmt/clippy.
- [ ] **Step 5: Commit** „OTA: Befehle zum Erzeugen, Signieren und Prüfen des Manifests“

### Task 4: Selbst-Update auf OTA umstellen (`src/selfupdate.rs`, `src/gui.rs`, `src/gui/pages.rs`, `src/tray.rs`, `src/main.rs`)

**Interfaces:**
- Consumes: Task 2.
- Produces:
  - `pub enum Check { UpToDate, Available(Release), NotConfigured, Failed(String) }` (`GhMissing`/`NotLoggedIn` entfallen)
  - `pub struct Release { pub version: String, pub manifest: ota::Manifest }`
  - `pub fn check() -> Check`, die neue Version nur bei `is_newer`.
  - `pub fn download(r: &Release) -> Result<Downloaded>`: Datei über `ota::pick_file(&r.manifest, ota::native_arch())` wählen (`None` ergibt den Fehler „Für diesen PC gibt es keine passende Datei“), Temp-Ordner wie bisher, `ota::download(version_url(version, &entry.file), entry.size + 1 MiB, …)` nach `update-agent.exe` im Temp-Ordner, dann Größe und `ota::file_sha256` gegen den Eintrag prüfen.
  - `pub fn release_notes(version: &str) -> Option<String>` über `ota::for_version`.
  - `file_sha256` per PowerShell entfällt, stattdessen überall `ota::file_sha256` (auch in `install_verified`).
- Entfernen: `gh_exe`, `gh`, `GH_HINT`, `refuse_elevated`, `parse_release`, `parse_notes`, `note_tags` samt Tests. `is_newer`, `parse_sha256` (wird nicht mehr gebraucht → entfernen) und `verified_args` mit ihren Tests bleiben bzw. werden angepasst.

- [ ] **Step 1: Tests:** `older_manifest_is_not_update` – eine reine Funktion `fn classify(m: &ota::Manifest, current: &str) -> Check` gibt `UpToDate` für `0.4.1` gegen `0.5.0`, `Available` für `0.5.1`.
- [ ] **Step 2–3:** umstellen. Tray-Text für `NotConfigured`: „Agent-Updates: in diesem Build nicht eingerichtet“. Den alten GitHub-CLI-Text in `agent_menu_text` und den Tests anpassen. Kommandozeile `self-update` ebenso.
- [ ] **Step 4:** fmt/clippy.
- [ ] **Step 5: Commit** „Selbst-Update über signiertes Manifest statt GitHub CLI“

### Task 5: Automatisch im geplanten Task (`src/main.rs`, `src/installer.rs`, `src/store.rs`, `src/gui/pages.rs`)

**Interfaces:**
- Consumes: Task 2, 4.
- Produces:
  - `Options.stop_running: bool` (Standard `true`, nicht in `to_args`). `install_from` ruft `stop_installed_instances` nur bei `true` auf.
  - `Config.disable_agent_auto_update: bool` (`#[serde(default)]`)
  - `fn self_update_unattended() -> Result<Option<String>>` in `main.rs`: gibt `Some(neue Version)` zurück, wenn installiert. Ablauf laut Spec A: `ota::latest` → `is_newer` → `ota::download` nach `sys::install_dir().join("update-agent.new.exe")` → Größe und Hash prüfen → `installer::install_from(&staged, &Options { stop_running: false, skip_user: true, keep_pid: Some(pid), ..Options::current() })` → Datei aufräumen.
  - Aufruf am Ende von `update(..)`, nur bei `quiet && admin && sys::running_installed() && !cfg.disable_agent_auto_update`. Fehler gehen ins Log (`FEHLER  Agent-Update – …`) und setzen nicht `all_ok = false`. Erfolg: Log, und der Benachrichtigungstext bekommt „· Update-Agent X installiert“.
  - `run_summary(ok, failed, reboot, agent: Option<&str>)`. Die Benachrichtigung kommt auch, wenn nur der Agent aktualisiert wurde.
  - Oberfläche: Checkbox unter *Allgemein*, Abschnitt „Agent-Updates“: „Update-Agent automatisch aktualisieren (bei den automatischen Updates)“.
- [ ] **Step 1: Tests:** `run_summary(0,0,false,Some("0.5.1")) == Some("Update-Agent 0.5.1 installiert")`, `run_summary(2,0,false,Some("0.5.1")) == Some("2 Updates installiert · Update-Agent 0.5.1 installiert")`. Bestehende Tests anpassen.
- [ ] **Step 2–4:** implementieren, fmt/clippy.
- [ ] **Step 5: Commit** „Geplanter Task installiert neue Agent-Versionen selbst“

### Task 6: Oberfläche – „bereit“ und Selbst-Neustart (`src/gui.rs`, `src/gui/pages.rs`, `src/tray.rs`)

**Interfaces:**
- Consumes: Task 4, 5.
- Produces:
  - `pub fn should_restart(installed: Option<&str>, own: &str, busy: bool) -> bool` in `gui.rs` (wahr nur bei `!busy` und `is_newer(installed, own)`)
  - Nach jeder Agent-Prüfung mit `Available`: Ist der Task eingerichtet und die Automatik an, zeigen Hinweisbalken und Tray „Update-Agent X wird bei den nächsten automatischen Updates installiert“, mit dem Knopf „Jetzt installieren“. Sonst wie bisher „installieren“, und die Benachrichtigung einmal pro Version heißt „Update-Agent X ist bereit“.
  - Timer im Tray (`timer`, alle 10 min) und nach jeder Suche: `installer::installed_version()` lesen. Bei `should_restart` wie `relaunch_installed`: Einzelinstanz freigeben, Tray entfernen, `installed_exe gui --tray` starten (ohne `--tray`, wenn das Fenster sichtbar war), dann `exit(0)`.
- [ ] **Step 1: Test** `should_restart_only_when_idle_and_newer`: `(Some("0.5.1"),"0.5.0",false)` → true; `busy=true` → false; `Some("0.5.0")` → false; `None` → false; `Some("0.4.9")` → false.
- [ ] **Step 2–4:** implementieren, fmt/clippy.
- [ ] **Step 5: Commit** „Oberfläche startet sich nach einem Agent-Update selbst neu“

### Task 7: Veröffentlichung, Doku, Version

**Files:** `.github/workflows/build.yml`, `README.md`, `CHANGELOG.md`, `CLAUDE.md`, `docs/ota-einrichten.md` (neu), `Cargo.toml`, `Cargo.lock`

- [ ] **Step 0: ARM64 bauen.** `build.yml`: nach dem x64-Build `rustup target add aarch64-pc-windows-msvc` und `cargo build --release --target aarch64-pc-windows-msvc`, dann kopieren nach `target/release/update-agent-arm64.exe` und SHA256-Datei dazu. Beides kommt ins Artefakt. `ci.yml`: zusätzlicher Schritt `cargo clippy --target aarch64-pc-windows-msvc --all-targets -- -D warnings`.
- [ ] **Step 1: build.yml** nach „Release erstellen“ (nur bei Tag), mit `shell: pwsh`:
  1. `target/release/update-agent.exe make-manifest --exe x64=target/release/update-agent.exe --exe arm64=target/release/update-agent-arm64.exe --version <aus Tag ohne v> --notes release-notes.md --out manifest.json`
  2. `sign-manifest --in manifest.json --out manifest.sig` mit `env: UPDATE_SIGNING_KEY: ${{ secrets.UPDATE_SIGNING_KEY }}`
  3. `verify-manifest --in manifest.json --sig manifest.sig`
  4. `gh release create $tag update-agent.exe update-agent-arm64.exe manifest.json manifest.sig --repo dytonpictures/update-agent-releases --title "Update-Agent $tag" --notes-file release-notes.md` mit `GH_TOKEN: ${{ secrets.RELEASES_TOKEN }}`. Fehlt ein Secret: `throw "Secret … fehlt – siehe docs/ota-einrichten.md"`.
- [ ] **Step 2: `docs/ota-einrichten.md`:** die vier einmaligen Schritte aus der Spec, jeweils mit Klickpfad auf GitHub.
- [ ] **Step 3: README** (Abschnitte Selbst-Update/Verteilen, Sicherheit „Grenzen“: Schlüsselwechsel, Projektstruktur `ota.rs`), **CLAUDE.md** (Absatz „Selbst-Update“ neu), **CHANGELOG** `## 0.5.0`, Version 0.5.0.
- [ ] **Step 4:** fmt/clippy. Nach dem Push grüne CI auf dem PR.
- [ ] **Step 5: Commit** „0.5.0: OTA-Veröffentlichung in der CI, Doku“
