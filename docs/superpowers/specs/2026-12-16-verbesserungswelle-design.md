# Verbesserungswelle 1 – Design

Stand: 2026-12-16 · freigegeben vom Nutzer („pass leg los“) auf Basis des Vorschlags im Chat.

## Ziel und Warum

Der Agent soll bei Fehlschlägen sagen, **warum** etwas nicht geklappt hat, und vor größeren
Eingriffen ein **Sicherheitsnetz** anlegen. Heute sieht der Nutzer bei einem gescheiterten
Programm-Update nur „Der Installer hat einen Fehler gemeldet.“ – ohne Hinweis, was zu tun ist.

## Umfang

1. **Klare Fehlergründe** (winget, Chocolatey, Office)
2. ~~Robustere Programmliste~~ – **gestrichen**: Die Tabelle wird auf dem Entwickler-PC korrekt
   gelesen (11/11 Updates, keine gekürzten IDs, da die Ausgabe umgeleitet wird). winget 1.30
   hat keine JSON-Ausgabe; das PowerShell-Modul `Microsoft.WinGet.Client` ist nicht vorinstalliert
   und müsste zur Laufzeit aus dem Internet nachgeladen werden – widerspricht der Sicherheitsregel
   „nur feste Programme starten“.
3. **Wiederherstellungspunkt** vor Updates mit Adminrechten
4. **Selbst-Update** über die GitHub-CLI-Anmeldung des Nutzers (Entscheidung Nutzer: „Mit gh-Anmeldung“)

## Nicht-Ziele

- Keine eigene Fehlercode-Tabelle pflegen.
- Kein Wiederherstellungspunkt, der eine zusätzliche UAC-Abfrage auslöst.
- Ein fehlgeschlagener Wiederherstellungspunkt blockiert nie ein Update.

## Ansätze (Fehlergründe)

| Ansatz | Bewertung |
|---|---|
| Fehlercodes fest im Code als Tabelle | veraltet mit jeder winget-Version, nur eine Sprache |
| **`winget error --input <code>` zur Laufzeit** (gewählt) | offizielle, lokalisierte Beschreibung der installierten winget-Version; lokal, kein Netz; ein zusätzlicher Prozessstart nur im Fehlerfall |
| Letzte Zeilen der winget-Ausgabe anzeigen | sprachabhängig, oft Fortschrittsbalken-Reste |

## Design

### 1. Fehlergründe

- Neuer Rückgabetyp `apps::Installed { Done, RebootRequired }`; ein Fehlschlag ist ein `Err` mit
  lesbarem Grund. Ersetzt `Result<bool>` in `winget`, `choco`, `apps` (Office wird angepasst).
- **winget:** Exit-Code als HRESULT lesen.
  - `0x8A150109` (Neustart zum Abschließen nötig) und `0x8A15010B` (Neustart eingeleitet) gelten
    als **Erfolg mit Neustart** – heute fälschlich als Fehlschlag gezählt.
  - Alle anderen Codes: `winget error --input 0x…` aufrufen, Ausgabe parsen
    (Zeile 1 `0x8a150101 : SYMBOL`, Zeile 2 Beschreibung) → „Die Anwendung wird zurzeit
    ausgeführt. … (0x8A150101)“. Scheitert das, Rückfall auf „winget-Fehlercode 0x…“.
- **Chocolatey:** 1641/3010 → Erfolg mit Neustart. Sonst die letzte `ERROR:`-Zeile aus der
  Ausgabe (im stillen Modus), sonst „Chocolatey-Fehlercode N“.
- **Anzeige:** bestehende Wege – Tooltip in der Zeile, Verlauf, Log, Admin-Report (`elevated.rs`).
  Erfolg mit Neustart: Zeile „OK“, Hinweis „Neustart nötig“ im Verlauf; der vorhandene
  Neustart-Hinweis der Oberfläche wird ausgelöst.

### 3. Wiederherstellungspunkt

- `restore::create(beschreibung)` per PowerShell `Checkpoint-Computer` (fester Pfad, Zeitlimit
  10 Min.). Ergebnis: erstellt / übersprungen (Windows erlaubt standardmäßig nur einen pro
  24 h) / Fehler (z. B. Computerschutz aus) – jeweils nur ins Log/Verlauf.
- Wann: einmal pro Lauf, bevor mit Adminrechten installiert wird – im Admin-Teil der Oberfläche
  (`elevated-install`, Chocolatey/Windows Update) und bei `update-agent update` als Admin
  (u. a. geplanter Task). Ohne Adminrechte (reine winget-Updates aus der Oberfläche) nicht.
- Einstellung `disable_restore_point` (Standard `false`), schaltbar unter
  *Einstellungen → Allgemein*; README und Konfigurations-Tabelle ergänzen.

### 4. Selbst-Update (über gh)

Ansätze: (a) öffentliches Release-Repo ohne Anmeldung, (b) **gh-Anmeldung auf dem PC (gewählt
vom Nutzer)**, (c) zurückstellen. (b) braucht kein zweites Repo, funktioniert aber nur auf PCs mit
installierter und angemeldeter GitHub CLI.

- **gh finden:** nur feste Pfade `%ProgramFiles%\GitHub CLI\gh.exe` (Standard der winget/MSI-
  Installation). Nie über PATH. gh läuft immer **ohne** Adminrechte (Anmeldung ist pro Benutzer).
- **Prüfen:** `gh release view --repo dytonpictures/update-agent --json tagName,isDraft,isPrerelease`
  → Tag `vX.Y.Z` mit `installer::VERSION` vergleichen (`apps::compare_versions`).
- **Laden:** `gh release download <tag> --pattern update-agent.exe* --dir <neuer Temp-Ordner> --clobber`,
  dann SHA256 der EXE gegen `update-agent.exe.sha256` prüfen (Hash in Rust berechnen – kein
  zusätzliches Crate nötig? → Umsetzer: `Get-FileHash` per PowerShell ist erlaubt und bereits
  Muster im Projekt). Stimmt der Hash nicht: abbrechen, Datei löschen, Fehler melden.
- **Installieren:** die geladene EXE mit `install-self` per UAC starten (`installer::run_elevated`-
  Muster, aber mit der geladenen EXE als Programm), Optionen vom aktuellen Zustand übernehmen
  (Autostart an/aus, Startmenü vorhanden; der geplante Task bleibt unangetastet, da er auf den
  gleichen Pfad zeigt). Danach installierte Version starten, alte Instanz beenden – wie beim
  bestehenden „Installierte Version ersetzen“.
- **Bedienung (meine Entscheidung):** nie automatisch installieren, immer auf Klick.
  - Oberfläche: *Einstellungen → Info* zeigt „Agent-Update: Version X verfügbar“ mit Schaltfläche
    *Jetzt aktualisieren*; zusätzlich ein Hinweisbalken in der Übersicht, wenn eine neue Version da ist.
  - Tray: bei der 6-Stunden-Suche mitprüfen, Benachrichtigung „Neue Agent-Version X“ (einmal pro Version).
  - CLI: `update-agent self-update [--check]`.
  - Ist gh nicht installiert / nicht angemeldet: verständlicher Hinweis mit den zwei Befehlen
    (`winget install --id GitHub.cli -e`, `gh auth login`), kein Fehler-Spam im Log.
  - Läuft der Agent nicht aus dem Installationsordner (heruntergeladene Kopie): kein Selbst-Update anbieten.
- **Sichtbarkeit (Ergänzung 2026-12-17, Nutzer: „alle vier Punkte … sichtbarer, was getan wird,
  keine Verwirrung“):**
  1. *Tray-Menü:* Eintrag „Agent auf Version X aktualisieren“ (nur sichtbar/aktiv, wenn eine neue
     Version gefunden wurde) – startet denselben Ablauf wie die Schaltfläche im Fenster.
  2. *Tray-Symbol:* der orange Punkt erscheint auch bei verfügbarem Agent-Update; der Tooltip nennt es.
  3. *Rückmeldung nach dem Update:* beim ersten Start einer neuen Version Meldung
     „Update-Agent wurde von A auf B aktualisiert“ – im Verlauf, als Hinweisbalken in der Übersicht
     (bis zum Schließen) und als Benachrichtigung, wenn das Fenster nicht offen ist. „Was ist neu“:
     Release-Notizen (`gh release view vB --json body`), falls gh verfügbar – unter
     *Einstellungen → Info*. Gemerkte Version: `%LOCALAPPDATA%\update-agent\last-version.txt`
     (Neuinstallation ohne Datei → keine Meldung, nur merken).
  4. *Eigene Version sichtbar:* in der Statuszeile der Übersicht („Update-Agent 0.4.0“). **Nicht**
     im Fenstertitel – der Titel dient der Einzelinstanz-Erkennung (`FindWindowW`) über Versionen hinweg.
- **Voraussetzung:** Der Tray-Absturz vom 2026-12-17 00:51 (`muda` „RefCell already borrowed“ in
  einer Funktion ohne Unwind → Prozessabbruch) wird vor dem neuen Tray-Eintrag untersucht und behoben.
- **Grenzen:** Die Prüfsumme kommt aus demselben Release – sie schützt vor beschädigten Downloads,
  nicht vor einem kompromittierten Repo. Echte Absicherung bringt erst die Code-Signierung (siehe README).

## Dem Umsetzer überlassen

Namen von Hilfsfunktionen, genaue Texte, Aufteilung in Module.
