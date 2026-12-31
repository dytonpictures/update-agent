# Architektur: Linux (Ubuntu)

`src/linux/` ist ein eigener Teil mit demselben Prinzip wie Windows. Eine eigene Serverversion des Agenten gibt es nicht (Projektentscheidung). macOS: `main` meldet „noch nicht unterstützt“.

- **Fenster** (`gui.rs`, egui).
- **Symbol im Infobereich** (`tray.rs`, GTK/AppIndicator) ist ein **eigener Prozess**: Unter Wayland lässt sich ein Fenster nicht verstecken. Schließen des Fensters startet den Tray.
- **Kommandozeile:** `check`, `update`, intern `elevated-update [--json]` und `write-icon`.
- **Quellen:** apt, Snap, Flatpak.
- **Pakete:** `.deb` für amd64 und arm64 (`packaging/linux/build-deb.sh` baut für den Rechner, auf dem es läuft; die CI nutzt dafür je einen Runner `ubuntu-24.04` und `ubuntu-24.04-arm`). Das Symbol-Zeichnen (`write-icon`) läuft im Skript mit der frisch gebauten Datei, deshalb baut ein ARM-Paket nur auf ARM.
- **Rootrechte** nur über `pkexec` aus der root-eigenen Datei (`proc::exe_is_protected`) oder über sudo/systemd-Timer. Der Root-Teil sucht frisch, installiert nur Bestätigtes und liest Einstellungen nur aus `/etc/update-agent/`.
- **Sperren** per `flock` (`proc::Lock`) in `$XDG_RUNTIME_DIR/update-agent/`.
- **Gemeinsam mit Windows:** `icon.rs`, `text.rs`, `version.rs`, `ota.rs` (Plattformteile per `cfg`).
- **Selbst-Update** (`linux/agent/selfupdate.rs`): `selbst-update.md`.

## Bauen und Testen

`cargo clippy` und `cargo test` laufen lokal und brauchen `libgtk-3-dev libxdo-dev libayatana-appindicator3-dev`. In CI prüft der Job „Linux“; `linux-build.yml` baut das `.deb`-Artefakt.

## Oberfläche und Automatisierung ab 0.5.0

`fenster/system.rs` liest den systemd-Timer und installierte dpkg-Pakete im Hintergrund. Dashboard, Versionsverlauf, Suchfenster und Protokollfilter liegen in `kern`. Die Warteschlange zeigt die Auswahl der aktuellen Sitzung. Für Installationen gelten weiterhin die systemweiten Regeln des Timers.
