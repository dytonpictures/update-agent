# Plan: 0.4.9 mit gemeinsamem Kern

Entwurf: `docs/superpowers/specs/2026-12-21-gemeinsamer-kern-design.md` · Begriffe: `GLOSSARY.md`

**Ziel:** Ein gemeinsames Modell für Windows und Linux, das Verhalten bleibt gleich. Veröffentlicht wird erst danach.
**Freigaben:** PRs werden bei grüner CI gemergt. Tag und „latest“ nur auf gesonderten Wunsch.
**Nummern** = Tickets in `docs/tickets/`.

## Jetzt, ohne Schlüssel
- 02: PR #23 mergen (Linux-Einstellungen für das Selbst-Update).
- 03: Gekürzte `CLAUDE.md`, Glossar, Entwurf und Tickets mergen.
- 04: PR #8 reparieren.
- 01, Vorbereitung: Umgebung `release` anlegen, `build.yml` darauf umstellen, `main` und Tags `v*` schützen.

## Gemeinsamer Kern
- 05: Code ordnen, nur verschieben.
- 06 bis 09, Linux: apt zuerst, dann Kommandozeile, Rechteteil, Fenster und Tray.
- 10 bis 12, Windows: Kommandozeile, Rechteteil, Fenster und Tray (mit Test auf deinem PC).
- 13: Alte Typen und Abläufe entfernen.

## Sobald du den Schlüssel zur Hand hast (spätestens vor dem Release)
- 01, Abschluss: Du trägst den Schlüssel in `release` ein, danach wird das alte Repo-Secret gelöscht.

## Workflows und Release
- 14: Release-Ablauf härten.
- 15: CI schneller, Testdateien je PR.
- 16: Notizen ergänzen (du liest gegen), Tag `v0.4.9` neu auf `main` setzen, Vorabversion testen, dann „latest“.
- Den alten lokalen Tag `v0.4.9` vorher nicht pushen.

## Später, noch ohne Tickets (streich, was du nicht willst)
- UAC: nur eine Abfrage pro Lauf (erst `winget list --scope machine` und `user` auf Windows prüfen).
- Performance: Dauer messen, Quellen gleichzeitig durchsuchen, Speicher, weniger PowerShell, parallele Downloads testen.
- Sicherheit: Chocolatey-Ordnerrechte, Adminteil nur aus der installierten Kopie, getrenntes Admin-Konto, Programm signieren.
- Bedienung: Neustart mit Rückfrage, Installation anhalten, Version überspringen, Zeitplan richtig anzeigen.
- Kleines: Downgrade per Kommandozeile merken, Bildschirmleser, „zuletzt gesucht“ mit Datum, Ideenliste aktualisieren.
- eframe-Update (PR #7).
