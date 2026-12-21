# Update-Agent für Ubuntu – Stufe 1 (Kommandozeile) – Plan

**Issue:** #16. **Branch:** `claude/linux-ubuntu`, baut auf PR #15 auf (0.4.6 bleibt davon unberührt).
**Vorgaben des Nutzers (20.12.2026):** Ubuntu zuerst; reine Desktop-Anwendung mit Fenster und Tray, **keine
eigene Serverversion**; Quellen apt, Snap und Flatpak, wenn vorhanden; macOS nur vorbereiten (kein
Apple-Entwicklerkonto). Die Kommandozeile dieser Stufe ist die Grundlage für Stufe 2 (Oberfläche und Tray
nutzen dieselben Funktionen) und bleibt wie unter Windows als Zusatz erhalten, wird aber nicht als
Serverprodukt ausgebaut.

## Ziel dieser Stufe
Eine Linux-Version derselben EXE-Codebasis, die unter Ubuntu Updates findet und installiert – zuerst als
Kommandozeile mit automatischen Updates über einen systemd-Timer und als `.deb`-Paket. Oberfläche und Tray
für Linux sind Stufe 2 (eigener PR), macOS Stufe 3.

## Regeln
- **Windows bleibt unverändert:** Windows-Module werden nur mit `#[cfg(windows)]` ausgeblendet, kein Umbau.
  Windows-CI, Release und OTA laufen wie bisher. Windows-only-Abhängigkeiten ziehen unter
  `[target.'cfg(windows)'.dependencies]` um (Cargo.lock bleibt gleich).
- **Sicherheit wie unter Windows:**
  - Programme nur über feste Pfade (`/usr/bin/apt-get`, `/usr/bin/snap`, `/usr/bin/flatpak`, `/usr/bin/pkexec`),
    nie über `PATH` oder eine Shell; Paketnamen nur als einzelne Argumente und streng geprüft.
  - Jeder Prozess mit Zeitlimit.
  - **Fehlende Adminrechte nie umgehen:** Rootrechte nur über `pkexec` (fragt nach dem Passwort, wie UAC) oder
    `sudo`/systemd. Der Root-Teil läuft nur aus einer geschützten Kopie (Datei und Ordner gehören root, für
    andere nicht beschreibbar) und installiert nur Pakete, die eine frische Abfrage als veraltet bestätigt.
  - Der Root-Teil liest keine Einstellungen aus dem Benutzerordner; der Timer liest nur
    `/etc/update-agent/config.json` (gehört root). Ausschlüsse dürfen nur einschränken.
- Parser als reine Funktionen mit Tests; die Tests laufen unter Linux in der CI.

## Aufgaben
1. **Plattform-Trennung:** `main.rs` blendet Windows-Teile mit `cfg(windows)` aus; `main` je Plattform;
   macOS-Start meldet „noch nicht unterstützt“. `text.rs` bleibt gemeinsam.
2. **`src/linux/`**
   - `proc.rs`: Prozess mit Zeitlimit, feste Pfade, `is_root` (`geteuid`), `exe_is_protected`.
   - `apt.rs`: `apt list --upgradable` parsen; `is_package_name`.
   - `snap.rs`: `snap refresh --list` parsen.
   - `flatpak.rs`: `flatpak remote-ls --updates --columns=application,version,origin` parsen (System und Benutzer).
   - `mod.rs`: Befehle `check`, `update [--yes] [--quiet]`, intern `elevated-update --apt … --snap … --flatpak …`;
     Ausschlüsse aus `/etc/update-agent/config.json`; Neustart-Hinweis über `/var/run/reboot-required`;
     Log nach `/var/log/update-agent.log` (root) bzw. `~/.local/state/update-agent/update-agent.log`.
3. **Automatische Updates:** `packaging/linux/update-agent.service` + `.timer` (wöchentlich, `Persistent=true`,
   zufällige Verzögerung), im Paket enthalten, aber aus – einschalten mit `systemctl enable --now update-agent.timer`.
4. **Paket und CI:** Linux-Job in `ci.yml` (Format, Clippy, Tests unter Ubuntu); Workflow `linux-build.yml` baut
   `update-agent_<version>_amd64.deb` als Artefakt (kein Release).
5. **Doku:** README-Abschnitt „Linux (Ubuntu)“, Projektstruktur, CLAUDE.md.

## Später
- Stufe 2: Oberfläche und Tray unter Linux (egui läuft dort; Tray über StatusNotifier/AppIndicator).
- OTA für Linux: eigene apt-Quelle oder signiertes Manifest mit `.deb`.
- Stufe 3: macOS (Homebrew, App Store über `mas`, `softwareupdate`), sobald ein Apple-Entwicklerkonto da ist.
