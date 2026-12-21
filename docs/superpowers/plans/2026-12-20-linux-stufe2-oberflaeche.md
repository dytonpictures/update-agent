# Update-Agent für Ubuntu – Stufe 2 (Fenster und Tray) – Plan

**Issue:** #16. **Branch:** `claude/linux-ubuntu` (PR #17, baut auf Stufe 1 auf).
**Vorgabe des Nutzers (20.12.2026):** „gleiche wie bei Windows das Prinzip bauen“ – reine Desktop-Anwendung,
keine Serverversion.

## Ziel
Unter Ubuntu verhält sich der Agent wie unter Windows: Start ohne Befehl öffnet das Fenster, die Liste zeigt
alle Updates (apt, Snap, Flatpak) mit Häkchen, „Ausgewählte installieren“ fragt einmal nach dem Passwort,
ein Symbol im Infobereich sucht alle 6 Stunden im Hintergrund (nicht im Akkubetrieb) und meldet neue Updates.

## Entscheidungen
- **Eigene Linux-Oberfläche** in `src/linux/gui.rs` und `src/linux/tray.rs`; die Windows-Oberfläche bleibt
  unverändert (Regel aus Stufe 1). Gemeinsam genutzt werden nur reine Teile: `icon.rs` (Symbol, PNG) und
  `text.rs` (`count`).
- **Zwei Prozesse statt verstecktem Fenster:** Unter Wayland (Standard bei Ubuntu) kann ein Fenster nicht
  zuverlässig versteckt werden. Deshalb ist das Tray-Symbol ein eigener, kleiner Prozess (`update-agent tray`,
  GTK/AppIndicator) und das Fenster (`update-agent gui`) endet beim Schließen. Läuft dabei noch kein
  Tray-Symbol, startet das Fenster es – für den Nutzer wie unter Windows: Schließen = weiter im Infobereich.
- **Einzelinstanz** je Rolle über eine Sperrdatei (`flock`) in `$XDG_RUNTIME_DIR/update-agent/`; ein zweiter
  Fensterstart holt das offene Fenster über einen Unix-Socket nach vorn.
- **Nie gleichzeitig installieren:** gemeinsame Sperre `arbeit.lock` für Fenster und Tray (wie `WorkLock`).
- **Rootrechte nur wie in Stufe 1:** Fenster und Tray laufen ohne root und starten für apt/Snap/System-Flatpak
  `pkexec /usr/bin/update-agent elevated-update …`. Der Root-Teil schreibt am Ende eine Ergebniszeile
  (`UPDATE-AGENT-ERGEBNIS {json}`) mit erledigten und fehlgeschlagenen Paketen; Benutzer-Flatpaks ohne root.
- **Automatische Updates** = vorhandener systemd-Timer. Ein-/Ausschalten über
  `pkexec /usr/bin/systemctl enable|disable --now update-agent.timer` (feste Argumente, kein eigener
  Root-Code), Status über `systemctl is-enabled`.
- **Autostart des Tray-Symbols:** Das Paket legt `/etc/xdg/autostart/update-agent.desktop` an (wie unter
  Windows standardmäßig an). Abschalten pro Benutzer nach XDG-Regel über
  `~/.config/autostart/update-agent.desktop` mit `Hidden=true`.
- **Benachrichtigungen** über `/usr/bin/notify-send` (fester Pfad, fehlt es, passiert nichts).
- **Einstellungen der Oberfläche** (Ausnahmen, Snap/Flatpak abschalten) in
  `~/.config/update-agent/config.json` – dürfen nur einschränken. Für den Timer gilt weiter nur
  `/etc/update-agent/config.json`; die Oberfläche sagt das.
- **Ohne Befehl:** Fenster, wenn eine grafische Sitzung da ist (`WAYLAND_DISPLAY`/`DISPLAY`), sonst `check`.
- Nicht in dieser Stufe: Selbst-Update (kommt über das Paket), Fehlerbericht, Installieren über das Fenster
  (das `.deb` installiert), Ausnahmen für den Timer aus der Oberfläche.

## Aufgaben
1. **Kern umbauen** (`src/linux/mod.rs`): Suche und Installation liefern Ergebnisse statt nur Ausgaben;
   `RootResult` + `parse_result` (Test); `install(selection, on_status)` für Fenster/Tray; Sperren
   (`proc::Lock`), `on_battery` aus `/sys/class/power_supply` (reine Funktion + Test), `notify`.
2. **Fenster** (`src/linux/gui.rs`): Seiten Updates, Verlauf, Allgemein, Automatische Updates, Ausnahmen,
   Über; Lade-Symbol nur über eigenes `spinner` (4 Bilder/s); Hinweis auf nötigen Neustart.
3. **Tray** (`src/linux/tray.rs`): GTK-Hauptschleife, Menü (Status, Öffnen, Jetzt suchen, Alle installieren,
   Beenden), Hintergrundsuche alle 6 h nach der Uhr, im Akkubetrieb ausgesetzt, Benachrichtigung bei neuen
   Updates; Autostart-Datei (reine Funktion + Test).
4. **Paket und CI:** Abhängigkeiten eframe/tray-icon/gtk für Linux; `.deb` mit Startmenü-Eintrag, Symbol
   (`write-icon`), Autostart; Abhängigkeiten im Paket; CI-Linux-Job und `linux-build.yml` mit GTK-Paketen;
   `cargo deny` prüft jetzt auch den Linux-Graph.
5. **Doku:** README (Linux-Abschnitt, Projektstruktur), CLAUDE.md, CHANGELOG nicht (kein Release).

## Prüfen
`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (Linux und beide Windows-Ziele),
`cargo test`, `cargo deny check` (beide Ziele), `.deb` bauen und installieren, Fenster und Tray unter Xvfb
starten und Bildschirmfoto prüfen.

## Abweichungen
- Stufe 2 liegt im selben Branch/PR wie Stufe 1 (#17) statt in einem eigenen PR – freigegeben sind nur die
  Branches `claude/zealous-franklin-qx16b6` und `claude/linux-ubuntu`.
- `cargo deny` prüft jetzt auch Linux. Dafür nötig: Lizenzen MPL-2.0 (option-ext) und
  „Apache-2.0 WITH LLVM-exception“ (nur beim Bauen) sowie zwei Ausnahmen für quick-xml 0.30, das nur beim
  Kompilieren in einem Makro der Barrierefreiheit läuft (Begründung in `deny.toml`).
