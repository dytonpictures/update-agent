# Update-Agent

Ein kleines Windows-Tool in Rust, das Updates an einer Stelle bündelt:

- **Programme** über [winget](https://learn.microsoft.com/windows/package-manager/winget/)
- **Programme** über [Chocolatey](https://chocolatey.org/), falls installiert
- **Microsoft 365 / Office** (Click-to-Run), falls installiert
- **Windows Update** über die offizielle Windows-Update-API

Bedienbar per **Oberfläche** (Doppelklick) oder **Kommandozeile**, mit Ausschlussliste, Log und optionalen automatischen Updates über die Aufgabenplanung.

> **Status:** frühe Version. Das Programm wird ausschließlich in der Cloud gebaut (siehe [Bauen](#bauen)) und ist noch nicht signiert.

---

## Inhalt

- [Funktionen](#funktionen)
- [Voraussetzungen](#voraussetzungen)
- [Installation](#installation)
- [Auf andere PCs verteilen](#auf-andere-pcs-verteilen)
- [Oberfläche](#oberfläche)
- [Kommandozeile](#kommandozeile)
- [Automatische Updates](#automatische-updates)
- [Konfiguration](#konfiguration)
- [Log](#log)
- [Smart App Control & Signierung](#smart-app-control--signierung)
- [Linux (Ubuntu)](#linux-ubuntu)
- [Bauen](#bauen)
- [Projektstruktur](#projektstruktur)
- [Bekannte Einschränkungen](#bekannte-einschränkungen)

---

## Funktionen

| Funktion | Details |
|---|---|
| Programm-Updates (winget) | Listet und aktualisiert alle Programme, die winget kennt – still im Hintergrund, Paket für Paket. |
| Programm-Updates (Chocolatey) | Wird automatisch erkannt. Mit `choco pin` gesperrte Pakete werden übersprungen. |
| Keine Doppel-Updates | Kennen winget und Chocolatey dasselbe Programm (z. B. `Mozilla.Firefox` / `firefox`), aktualisiert nur Chocolatey. |
| Microsoft 365 / Office | Erkennt Click-to-Run-Office, vergleicht mit Microsofts offiziellem Release-Feed des installierten Kanals und aktualisiert über `OfficeC2RClient.exe`. Sind Office-Programme geöffnet, fragt Office selbst nach. Auch eine bestimmte/ältere Version ist wählbar. |
| Windows Update | Sucht, lädt und installiert die normalen Windows-Updates. **Optionale Updates** (Treiber, Vorschau-Updates) zeigt der Agent extra an; sie werden nur installiert, wenn man sie anhakt – nie automatisch. |
| Neustart-Erkennung | Erkennt, wenn Windows auf einen Neustart wartet; optional automatischer Neustart mit 5 Minuten Vorwarnung. |
| Wiederherstellungspunkt | Vor Windows-, Chocolatey-Updates und dem geplanten Task wird ein Systemwiederherstellungspunkt angelegt (höchstens einer pro 24 Stunden, abschaltbar). Schlägt das fehl, laufen die Updates trotzdem. |
| Klare Fehlergründe | Schlägt ein Update fehl, steht der Grund im Tooltip, im Verlauf und im Log – bei winget die offizielle Beschreibung des Fehlercodes (z. B. „Die Anwendung wird zurzeit ausgeführt …“). Updates, die nur noch einen Neustart brauchen, zählen als erfolgreich. |
| Agent-Update | Prüft bei jeder Suche, ob es eine neue Version des Agenten gibt, und zeigt sie im Fenster, im Tray-Menü, am Tray-Symbol und als Benachrichtigung. Mit eingerichteten automatischen Updates installiert der geplante Task sie selbst (abschaltbar); sonst auf Klick. Jede neue Version ist signiert und wird vor der Installation geprüft. Danach meldet der Agent „wurde von A auf B aktualisiert“ samt „Was ist neu“. |
| Ausschlussliste | Einzelne Programme dauerhaft von Updates ausnehmen. |
| Infobereich (Tray) | Läuft nach dem Schließen im Tray weiter, sucht standardmäßig alle 6 Stunden nach Updates; optional mit Windows starten. |
| Automatik | Täglicher oder wöchentlicher Lauf über die Windows-Aufgabenplanung. |
| Log | Jede Aktion wird mit Zeitstempel protokolliert. |

## Voraussetzungen

- Windows 10 oder 11
- **winget** („App Installer“ aus dem Microsoft Store – auf aktuellen Systemen vorinstalliert)
- **Chocolatey** – optional
- **Administratorrechte** für Windows Update und Chocolatey. Programm-Updates über winget funktionieren auch ohne.

## Installation

Die EXE installiert sich selbst – es gibt keinen separaten Installer.

**Per Oberfläche:** `update-agent.exe` doppelklicken → Hinweis *„Nicht installiert“* → **„Auf diesem PC installieren …“** → Optionen wählen → Windows fragt nach Administratorrechten → die installierte Version startet im Infobereich (unten rechts), eine Benachrichtigung sagt Bescheid. Ein Klick auf das Symbol öffnet das Fenster.

**Per Befehl** (auch für mehrere PCs, ohne Klicks):

```powershell
.\update-agent.exe install-self --autostart --launch
.\update-agent.exe install-self --autostart --schedule 03:00 --day SUN   # mit wöchentlichem Auto-Update
```

Die Installation legt an:

| Was | Wo |
|---|---|
| Programm | `C:\Program Files\UpdateAgent\update-agent.exe` (nur Admins dürfen ändern) |
| Eintrag in **Apps & Features** | Name, Version, *Deinstallieren* |
| Startmenü-Verknüpfung | „Update-Agent“ (abschaltbar: `--no-start-menu`) |
| Desktop-Verknüpfung | „Update-Agent“ auf dem öffentlichen Desktop – zum Starten von Hand, falls der Agent nicht läuft (abschaltbar: `--no-desktop` bzw. im Installations-Dialog) |
| Autostart im Tray | nur mit `--autostart` |
| Geplanter Task | nur mit `--schedule HH:MM` (optional `--day MON…SUN`) |

**Aktualisieren:** einfach die neue EXE starten → *„Installierte Version ersetzen …“* bzw. erneut `install-self` ausführen. Eine laufende alte Version (z. B. im Tray) wird dabei beendet und ersetzt.

**Deinstallieren:** über *Apps & Features*, *Einstellungen → Info → Deinstallieren* oder `update-agent uninstall`. Konfiguration und Log bleiben erhalten, außer mit `--purge`.

## Auf andere PCs verteilen

Verteilt wird über **GitHub-Releases** dieses öffentlichen Repositories. Jedes Release enthält `update-agent.exe` (x64), `update-agent-arm64.exe` (ARM64), je eine `.sha256`-Datei sowie `manifest.json` und `manifest.sig` für das Selbst-Update. Ab 0.4.8 kommen das Linux-Paket `update-agent_<version>_amd64.deb` (siehe [Linux](#linux-ubuntu)), ab 0.4.11 dessen eigenes signiertes Manifest `manifest-linux.json` / `manifest-linux.sig` (getrennt, weil ältere Windows-Agenten unbekannte Dateien im Manifest ablehnen) und je eine Software-Stückliste (SBOM, CycloneDX) für Windows und Linux dazu: `update-agent-sbom-windows.cdx.json`, `update-agent-sbom-linux.cdx.json` – sie listet alle enthaltenen Bibliotheken mit Version.

### Neue Version veröffentlichen

1. Version in `Cargo.toml` erhöhen (z. B. `0.4.6`), Abschnitt `## 0.4.6` in `CHANGELOG.md` schreiben, committen.
2. Tag setzen und pushen – die Pipeline baut (x64 und ARM64), testet, signiert das Manifest und erstellt das Release:

   ```powershell
   git tag v0.4.6
   git push origin v0.4.6
   ```

   Die Pipeline bricht ab, wenn der Tag nicht zur Version in `Cargo.toml` passt, der CHANGELOG-Abschnitt fehlt oder der Signaturschlüssel fehlt bzw. nicht zum eingebauten öffentlichen Schlüssel passt. Einmalige Einrichtung des Schlüssels: [docs/ota-einrichten.md](docs/ota-einrichten.md).
3. Die Pipeline veröffentlicht `vX.Y.Z` als **Beta**, `vX.Y.Z-early` als **Early Access**. Für jeden neuen Build die numerische Version erhöhen.
4. Nur eine reguläre Beta auf GitHub freigeben. Dazu „Set as a pre-release“ abwählen und „Set as the latest release“ anhaken. Für Early Access zuerst eine höhere Beta bauen.
   **Im Notfall zurückziehen** (solange es eine Vorabversion ist): Release und Tag löschen (`git push --delete origin v0.4.6`). Ist eine Version schon freigegeben, hilft nur eine neue, höhere Version – Agenten installieren nie eine ältere.

### Auf einem anderen PC installieren

Neueste Version holen, Prüfsumme kontrollieren und installieren – ohne Anmeldung (auf ARM64-PCs `update-agent-arm64.exe` statt `update-agent.exe` laden):

```powershell
$d = "$env:TEMP\update-agent"; New-Item -ItemType Directory -Force $d | Out-Null
$u = "https://github.com/dytonpictures/update-agent/releases/latest/download"
Invoke-WebRequest "$u/update-agent.exe" -OutFile "$d\update-agent.exe"
Invoke-WebRequest "$u/update-agent.exe.sha256" -OutFile "$d\update-agent.exe.sha256"
$expected = (Get-Content "$d\update-agent.exe.sha256").Split(' ')[0]
$actual   = (Get-FileHash "$d\update-agent.exe" -Algorithm SHA256).Hash.ToLower()
if ($actual -ne $expected) { throw "Prüfsumme stimmt nicht – Datei NICHT ausführen!" }
& "$d\update-agent.exe" install-self --autostart --launch
```

Danach hält sich der Agent selbst aktuell (siehe [Selbst-Update](#selbst-update)); die Befehle oben braucht es nur für die Erstinstallation.

### Selbst-Update

- Bei jeder Suche lädt der Agent `manifest.json` und `manifest.sig` des neuesten Releases (über `curl.exe` aus System32, nur HTTPS, ohne Anmeldung). Das Manifest nennt Version, Notizen und je Architektur Datei, Größe und SHA256.
- Die **Ed25519-Signatur** wird mit dem in die EXE eingebauten öffentlichen Schlüssel geprüft. Nur ein signiertes Manifest mit **höherer** Version gilt; die EXE muss Größe und SHA256 aus dem Manifest haben. Es wird automatisch die passende Datei für x64 oder ARM64 gewählt.
- **Mit automatischen Updates** (geplanter Task) installiert der nächste Lauf die neue Version selbst, ohne Rückfrage – abschaltbar unter *Einstellungen → Update-Agent selbst* (`disable_agent_auto_update`). Die Oberfläche startet sich danach von allein neu, sobald nichts mehr läuft.
- **Ohne Task:** Hinweis „Update-Agent X ist bereit“ mit „Jetzt installieren“ (Windows fragt nach Administratorrechten) oder `update-agent self-update`.
- Ein Build ohne eingebauten Schlüssel meldet „Agent-Updates sind in diesem Build nicht eingerichtet“ und installiert nie etwas.
- **Update-Kanal** unter *Einstellungen → Allgemein* oder per `update-agent channel stable`, `beta` oder `early-access`. **Stabil** ist voreingestellt und folgt GitHub „Latest“. **Beta** erhält zusätzlich reguläre Vorabversionen. **Early Access** erhält auch frühe Testversionen. Die Wahl gilt für alle Benutzer und erfordert Administratorrechte. Der Agent prüft Signatur und Prüfsumme und installiert nur höhere Versionen. Beim Wechsel zurück auf Stabil bleibt die installierte Version erhalten, bis sie überholt wird.

> Hinweis: Auf PCs mit aktivem **Smart App Control** wird die (noch unsignierte) EXE blockiert – siehe [Smart App Control & Signierung](#smart-app-control--signierung).

Ohne Installation läuft die EXE auch direkt (z. B. aus „Downloads“); automatische Updates und das Selbst-Update gibt es aber nur für die installierte Version in `C:\Program Files\UpdateAgent\`.

## Oberfläche

Mit `update-agent gui` öffnest du das Fenster direkt. Die installierte EXE startet ohne Argumente standardmäßig im Infobereich. Ein zweiter Start zeigt das Fenster.

```
┌─ Update-Agent ──────────────────────────────────────────────────────┐
│ ▼ Übersicht        │ ✓ 3 Updates verfügbar · zuletzt gesucht 14:02   │
│     Updates        │ [Nach Updates suchen] [3 Updates installieren]  │
│     Verlauf        │ ▼ Programme (3)                                 │
│ ▼ Einstellungen    │   ☑ winget  Mozilla Firefox  120.0 ↑ 121.0  …   │
│     Allgemein      │   ☑ choco   python           3.15.0 ↑ 3.15.3 …  │
│     Automatisch    │ ▼ Windows Update (1)                            │
│     installieren   │   ☑ Windows-Updates mitinstallieren             │
│     Ausschlüsse    ├─ Verlauf ───────────────────────────────────────┤
│     Info           │ 14:02:11  3 Programm-Updates gefunden          │
└─────────────────────────────────────────────────────────────────────┘
```

- **Navigation** links oder bei schmalen Fenstern oben. Die Einstellungen lassen sich auch bei geringer Fensterhöhe durchblättern.
  - **Allgemein** enthält Startverhalten, Suchregeln, Benachrichtigungen, Paketquellen und Update-Kanal.
  - **Automatisch installieren:** täglich oder an einem Wochentag, mit Status „eingerichtet / nicht eingerichtet“.
  - **Ausschlüsse:** Liste mit *Entfernen*, Feld zum *Hinzufügen*.
  - **Info:** Version, Rechte, Programmpfad (geschützt?), Konfiguration und Log mit *Öffnen*.
- Beim sichtbaren Programmstart wird sofort nach Updates gesucht (erneut: **F5**). Die Statuszeile zeigt „✓ Alles aktuell“ bzw. die Anzahl offener Updates und wann zuletzt gesucht wurde.
- Per Häkchen auswählen (oder **Alle auswählen / Keine**), dann **„N Updates installieren“**. Während der Installation zeigt ein **Fortschrittsbalken** „2 von 5“.
- Pfeile zeigen die Richtung: **↑** (grün) = Update, **↓** (orange) = Downgrade, **=** = gleiche Version.
- Das **„…“-Menü** jeder Zeile bietet: *Andere Version wählen (auch älter)*, *Wieder neueste Version verwenden*, *Von Updates ausschließen*. Ausgeschlossene Programme stehen eingeklappt unter **„Ausgeschlossen“**. Nach einem erfolgreichen Downgrade wird das Programm automatisch ausgeschlossen.
- Fehlgeschlagene Updates zeigen den Grund als **Tooltip**; Fehler im Verlauf sind rot markiert, **„Logdatei öffnen“** öffnet das komplette Log.
- Hinweise (Neustart nötig, Adminrechte nötig) erscheinen nur, wenn sie gerade zutreffen.
- **Benachrichtigungen:** Läuft der Agent im Tray, meldet eine Windows-Benachrichtigung neue Updates und das Ergebnis einer Installation (abschaltbar unter *Einstellungen → Allgemein*; Absender erscheint als „Update-Agent“ mit eigenem Symbol).
- Fenstergröße, -position und aufgeklappte Bereiche werden gemerkt.
- Ohne Adminrechte bietet das Fenster **„Als Administrator neu starten“** an.
- Suchen und Installieren laufen im Hintergrund – das Fenster bleibt bedienbar.

### Infobereich (Tray)

- **Fenster schließen** = der Agent läuft im Infobereich (unten rechts) weiter.
- **Beim Start** bleibt der installierte Agent standardmäßig im Infobereich. Unter *Allgemein* kannst du das Fenster beim Start einblenden lassen. Ohne verfügbares Tray öffnet sich das Fenster automatisch.
- **Linksklick** auf das Symbol öffnet das Fenster wieder.
- **Rechtsklick** öffnet das **Schnellmenü** – für die meisten Fälle braucht man das Fenster gar nicht:

  ```
   Update-Agent: 5 Updates verfügbar
   ─────────────────────────────
   Alle Updates installieren (5)
   Nur Programme aktualisieren
   Einzeln aktualisieren (4)   ▸  Firefox   120.0 → 121.0
                                  7-Zip     23.01 → 24.08
   Nach Updates suchen
   ─────────────────────────────
   Agent auf Version 0.4.6 aktualisieren
   Neu starten (Updates abschließen)
   Fenster öffnen
   ─────────────────────────────
   Beenden
  ```

- Ein **oranger Punkt** am Symbol zeigt verfügbare Updates (oder einen nötigen Neustart); der Tooltip nennt den Status.
- **Hintergrundsuche** läuft standardmäßig alle sechs Stunden im Netzbetrieb. Unter *Allgemein* lassen sich Suche, Abstand (15 bis 1440 Minuten), Akkubetrieb und bis zu zwei lokale Zeitfenster einstellen. Gleiche Grenzen erlauben den ganzen Tag, ein Ende vor dem Beginn gilt für die folgende Nacht. Der laufende Agent prüft jede Minute, ob die Suche fällig und erlaubt ist. Manuelles Suchen bleibt möglich und startet das Intervall neu. Automatische Installationen haben einen eigenen Zeitplan.
- „Neu starten“ ist nur aktiv, wenn Windows oder ein Installer einen Neustart verlangt und gerade nichts installiert wird.
- **„Mit Windows starten“** schaltet den Autostart ein. Ob dabei das Fenster erscheint, bestimmst du separat.
- Es läuft immer nur **eine Instanz** – ein zweiter Start holt das vorhandene Fenster nach vorn.

## Kommandozeile

```powershell
update-agent check                  # verfügbare Updates anzeigen (ändert nichts)
update-agent check --apps           # nur Programme
update-agent check --windows        # nur Windows Update

update-agent update                 # alles installieren, mit Rückfrage
update-agent update -y              # ohne Rückfrage
update-agent update --apps -y       # nur Programme
update-agent update --windows       # nur Windows Update (Admin)
update-agent update --reboot        # bei Bedarf neu starten (5 Min. Vorwarnung, abbrechen mit: shutdown /a)
update-agent update -y --quiet      # ohne Konsolenfenster, Ergebnis als Benachrichtigung (so läuft der Task)

update-agent versions Mozilla.Firefox              # verfügbare Versionen anzeigen
update-agent install Mozilla.Firefox --version 120.0   # bestimmte Version, auch älter (Downgrade)
update-agent install python --version 3.15.0 --choco   # dasselbe über Chocolatey (Admin)
update-agent versions office                           # Office-Versionen des installierten Kanals
update-agent install office --version 16.0.20625.20174 # Office auf eine bestimmte Version

update-agent exclude add Mozilla.Firefox   # winget-ID oder Chocolatey-Paketname
update-agent exclude remove Mozilla.Firefox
update-agent exclude list

update-agent log                    # letzte 30 Log-Einträge
update-agent log -l 100

update-agent gui --tray             # Start gemäß gespeicherter Fenstereinstellung
update-agent test-notification      # Testbenachrichtigung anzeigen
update-agent self-update --check     # neue Agent-Version vorhanden?
update-agent self-update             # Agent auf die neueste Version aktualisieren (fragt nach Adminrechten)
update-agent install-self --autostart   # auf diesem PC installieren (fragt nach Adminrechten)
update-agent uninstall              # wieder entfernen (--purge: auch Konfiguration und Log)

update-agent --help                 # Hilfe zu allen Befehlen
```

**Exit-Codes:** `0` = alles erfolgreich, `1` = einzelne Updates fehlgeschlagen, `2` = Fehler (z. B. fehlende Rechte).

## Automatische Updates

Richtet einen Task in der Windows-Aufgabenplanung ein, der `update-agent update --yes --quiet` mit höchsten Rechten ausführt: ohne Konsolenfenster (das man sonst versehentlich schließen und damit die Updates abbrechen könnte), danach eine Benachrichtigung wie „3 Updates installiert · Bitte neu starten“.

**Voraussetzung:** Der Agent ist [installiert](#installation) (`C:\Program Files\UpdateAgent\`, siehe [Sicherheit](#sicherheit)). Am einfachsten gleich beim Installieren mit `--schedule 03:00` bzw. im Installations-Dialog. Nachträglich (Administrator-Terminal, aus dem Installationsordner):

```powershell
update-agent schedule                      # täglich um 03:00
update-agent schedule --time "08:00,18:30" # täglich zu beiden Uhrzeiten
update-agent schedule --day SUN            # wöchentlich sonntags um 03:00
update-agent schedule --show               # Task anzeigen
update-agent schedule --remove             # Task entfernen
```

Der Task heißt `UpdateAgent` und läuft, **während du angemeldet bist** (winget ist an das Benutzerkonto gebunden). Er startet nie automatisch neu. Er läuft standardmäßig auch im Akkubetrieb, holt einen verpassten Termin nach (PC war aus) und wird spätestens nach 12 Stunden beendet. In der Oberfläche (*Einstellungen → Automatisch installieren*) geht das Einrichten auch ohne Administrator-Terminal – es kommt eine UAC-Abfrage. Ein mit einer älteren Version angelegter Task bekommt diese Einstellungen, sobald man ihn einmal neu einrichtet („Ändern“).

Die Oberfläche liest letzte und nächste Ausführung, Ergebnis und verpasste Termine aus der Windows-Aufgabenplanung. Pro Aufgabe sind bis zu 48 verschiedene Uhrzeiten möglich. Für eigene Wiederholungen verwende die Windows-Aufgabenplanung.

Unter **Automatisch installieren** kannst du geplante Läufe an Netzbetrieb, Akkustand, Speicher, eine ungetaktete Verbindung und Inaktivität binden. Bei einer Pause wartet der Agent bis zum nächsten Termin. Das Erkennen von Vollbild und geöffneten Programmen hängt von Windows und den Prozessnamen ab. Ein optionaler zweiter Versuch prüft das Paket erneut. Die Wartefrist betrifft reguläre Windows-Updates mit bekannter Kategorie und bekanntem Datum. Unter **Ausschlüsse** sperrst du eine bestimmte Programmversion mit `Paket-ID=Version`.

## Selbst-Update und Rückkehr zur vorherigen Version

Ab 0.5.0 prüft der installierende Agent die Versionsausgabe nach dem Austausch. Unter Windows stellt **Update-Agent** oder `update-agent rollback` die letzte geprüfte Sicherung wieder her. Die zurückgenommene Version bleibt für Selbst-Updates gesperrt. Unter Linux braucht die automatische Wiederherstellung ein passendes Paket aus einem früheren erfolgreichen Selbst-Update. Beim Wechsel von 0.4.12 auf 0.5.0 arbeitet noch der alte Installer.

## Konfiguration

Unter **Einstellungen → Info** öffnest du die tatsächlich verwendeten Ordner. Der installierte Agent speichert unter `C:\Program Files\UpdateAgent`. Die Kanalwahl gilt für den ganzen Rechner und erfordert Administratorrechte. Jedes Windows-Konto hat einen eigenen Datenordner. Die SID ist die eindeutige Windows-Kennung dieses Kontos.

| Pfad im Installationsordner | Inhalt |
|---|---|
| `system.json` | Geschützte Kanalwahl für alle Benutzer |
| `Daten\<SID>\config.json` | Persönliche Einstellungen, Ausschlüsse und Suchregeln |
| `Daten\<SID>\state.json` | Letzte Suche, zuletzt gestartete Version, Fehlerzähler, offener Fehler und Berichtskennung |
| `Daten\<SID>\app.ron` | Fensterposition und Ansicht der Oberfläche |
| `Daten\<SID>\update-agent.log` | Protokoll und bei Bedarf die vorherige Ausgabe mit Endung `.1` |

Bei der Installation richtet der Agent die Datenordner für vorhandene Konten ein. Bei einem Update durch einen alten Installer oder einem neuen Konto holt er das beim nächsten Start mit Administratorrechten nach. Solange kein Datenordner eingerichtet ist, verwendet der Agent wie die portable Version die bisherigen Pfade unter `%APPDATA%\update-agent` und `%LOCALAPPDATA%\update-agent`. Alte Profildateien bleiben bei der Übernahme als Sicherung erhalten. Temporäre Downloads für Selbst-Updates bleiben bis zur Prüfung in einem separaten temporären Ordner.

Die Systemdatei enthält zum Beispiel

```json
{
  "schema_version": 1,
  "channel": "stable"
}
```

Gültig sind `stable`, `beta` und `early-access`. Ohne Systemdatei liest der Agent die bisherige `kanal.txt`. Beim Speichern übernimmt er den Kanal in JSON und entfernt die alte Kanaldatei. Eine beschädigte oder unbekannte Systemkonfiguration schaltet keine Vorabversionen frei.

Beispiel für `config.json` mit einem täglichen Suchfenster von 08:00 bis 18:00 Uhr

```json
{
  "schema_version": 1,
  "show_on_start": false,
  "suche": {
    "aktiv": true,
    "intervall_minuten": 360,
    "akku": false,
    "von": 480,
    "bis": 1080
  },
  "exclude": ["Mozilla.Firefox", "python"],
  "disable_chocolatey": false
}
```

| Schlüssel | Bedeutung |
|---|---|
| `schema_version` | Aktuell 1. Ältere persönliche Einstellungen ohne diese Angabe werden übernommen. |
| `show_on_start` | `true` öffnet beim Start das Fenster. Standard ist der Infobereich. |
| `suche` | Abstand von 15 bis 1440 Minuten. `von` und `bis` sind Minuten seit Mitternacht von 0 bis 1439. Gleiche Werte erlauben den ganzen Tag. `akku` erlaubt die Suche im Akkubetrieb. |
| `exclude` | winget-IDs bzw. Chocolatey-Paketnamen, die nie aktualisiert werden (Groß-/Kleinschreibung egal). |
| `disable_chocolatey` | `true` = Chocolatey ignorieren, auch wenn es installiert ist. |
| `disable_office` | `true` = Microsoft 365/Office nicht prüfen. |
| `disable_notifications` | `true` = keine Windows-Benachrichtigungen. |
| `disable_restore_point` | `true` = keinen Wiederherstellungspunkt vor Updates mit Adminrechten anlegen. |
| `disable_agent_auto_update` | `true` = der geplante Task installiert neue Agent-Versionen nicht selbst (Hinweis kommt trotzdem). |

## Fehler melden

*Einstellungen → Info → Fehlerbericht erstellen …* stellt einen Bericht zusammen: Version, Windows-Version,
x64/ARM64, fehlgeschlagene Updates und die letzten 100 Log-Zeilen. Benutzername, PC-Name und der
Benutzerordner werden durch Platzhalter ersetzt. Prüfe den Text und entferne persönliche Daten und Zugangsdaten.

Mit eingerichtetem [Berichtsserver](docs/entwicklung/berichte.md) überträgt **Privat senden** unter Windows nur den sichtbaren Text an Supabase. Für drei verschiedene Kennungen mit passendem Fehler innerhalb von 30 Tagen erstellt das Projekt ein öffentliches GitHub-Issue mit Quelle, Fehlermerkmal und Zählern. Die einzelnen Berichte bleiben privat. Der stündliche Abruf löscht Berichte, die älter als 30 Tage sind. Bei einem Ausfall erfolgt die Löschung beim nächsten Abruf.

Fehlt in deiner Windows-Version die Serveradresse, kannst du über **Privaten Versand prüfen** eine signierte Freigabe von GitHub abrufen. Die Freigabe gehört zur installierten Version. Ein Wechsel des Update-Kanals ändert sie nicht. Dabei bleibt der Bericht auf deinem PC. Erst **Privat senden** überträgt ihn an Supabase. Die Freigabe gilt bis zum Schließen des Agenten.

**GitHub-Entwurf öffnen** überträgt den Text als Teil der Adresse an GitHub. Wer ihn dort abschickt, veröffentlicht den Bericht auf GitHub.

Nach einem Absturz, einer fehlgeschlagenen Suche oder fehlgeschlagenen Updates zeigt das Fenster
„Es ist ein Fehler passiert“ mit **Fehler melden …** und **Nicht melden**. Ohne Klick geht nichts raus.

Jeder Bericht trägt eine **zufällige Kennung** (`ua-` + 32 Zufallszeichen in
`state.json`). Sie entsteht nicht aus Benutzer, PC oder Hardware und zeigt nur,
welche Berichte vom selben PC kommen; *Zurücksetzen* erzeugt eine neue.

## Log

Datei: `C:\Program Files\UpdateAgent\Daten\<SID>\update-agent.log`

```
[2026-12-10 03:00:04] Update gestartet (apps=true, windows=true)
[2026-12-10 03:01:12] OK      [winget] Mozilla.Firefox 120.0 -> 121.0
[2026-12-10 03:02:40] OK      [choco] python 3.15.0 -> 3.15.3
[2026-12-10 03:15:09] WINUPD  [OK] 2026-12 Kumulatives Update für Windows 11 …
[2026-12-10 03:15:10] Update beendet (erfolgreich=true, neustart_noetig=true)
```

## Sicherheit

Der Agent läuft oft mit Administratorrechten. Deshalb gilt:

| Maßnahme | Warum |
|---|---|
| **Feste Pfade** für `powershell`, `schtasks`, `reg`, `shutdown` (System32), winget (über die Windows-API ermittelter App-Ordner) und Chocolatey (systemweite Variable in HKLM bzw. `ProgramData`) | Verhindert, dass ein untergeschobenes Programm gleichen Namens – z. B. neben der EXE oder über eine vom Benutzer geänderte Umgebungsvariable – mit Adminrechten gestartet wird. |
| **Geplanter Task nur aus `C:\Program Files\UpdateAgent\`** ([Installation](#installation)) | Der Task läuft mit höchsten Rechten. Läge die EXE in einem Benutzerordner, könnte jedes Programm sie austauschen und bekäme beim nächsten Lauf Adminrechte. |
| **Keine Ausführung beliebiger Befehle** | Der Agent startet nur winget, Chocolatey und die Windows-Update-API mit festen Argumenten; Paket-IDs werden nie über eine Shell interpretiert. |
| **Selbst-Update nur signiert** (Ed25519 über das Manifest, SHA256 und Größe der EXE, nur höhere Versionen, nur HTTPS) | Wer die Download-Adresse oder das Release manipuliert, kann ohne den privaten Schlüssel keine EXE unterschieben und keine ältere Version zurückspielen. Geladen wird nie mit Adminrechten in einen Benutzerordner und dann ausgeführt: Die geprüfte Datei wird im geschützten Programmordner erneut geprüft. |
| **Konfiguration wird atomar geschrieben** und bei Beschädigung **nicht überschrieben** | Die Ausschlussliste kann nicht verloren gehen; bei beschädigter Datei wird nichts vorausgewählt. |

**Stabilität:**

- **Zeitlimits** für alle externen Programme: Abfragen 5 Minuten, Installationen 60 Minuten, Windows-Update-Installation 4 Stunden. Hängt ein Installer, wird er beendet, statt den Agenten zu blockieren. Auf den Teil mit Adminrechten (UAC) wartet der Agent bis zu 12 Stunden – lange Windows-Updates gelten so nicht mehr fälschlich als „abgebrochen“.
- **Nur eine Installation gleichzeitig:** Fenster, Tray, Terminal und geplanter Task teilen sich eine Sperre.
- **Absturzschutz:** Fehler in Hintergrundaufgaben legen die Oberfläche nicht lahm. Abstürze werden ins Log geschrieben.
- **Log-Rotation** verschiebt das Log bei standardmäßig 1 MiB nach `update-agent.log.1`. Im Verlauf kannst du die Grenze für dein Konto ändern. Mit erhöhten Rechten bleibt sie bei 1 MiB. Exporte können persönliche Angaben enthalten und bleiben im Protokollordner, bis du sie löschst.
- **Windows-Updates, die eine Benutzereingabe verlangen,** werden übersprungen, damit die Installation nicht hängen bleibt.
- **Optionale Windows-Updates** installiert nur die Oberfläche, und nur angehakte. Der Teil mit Adminrechten bekommt dafür die Update-IDs, prüft sie streng (nur GUIDs) und installiert nur, was eine frische Suche findet. Der geplante Task und `update` installieren nie optionale Updates.

**Bekannte Restrisiken:**

- winget ist ein App-Alias im Benutzerprofil. Ein Programm, das bereits als dein Benutzer läuft, könnte diesen Alias manipulieren. Das betrifft nur Läufe **ohne** Adminrechte. Mit Adminrechten (automatische Updates, Fenster als Administrator) startet der Agent winget seit 0.4.7 aus dem geschützten Ordner `C:\Program Files\WindowsApps`.
- Was der Agent mit Adminrechten in deinen Benutzerordner schreibt (Log, Fehlerhinweis), schreibt er seit 0.4.7 nicht mehr, wenn dort eine Ordner-Verknüpfung liegt. Zwischen Prüfung und Schreiben bleibt ein sehr kurzes Zeitfenster.
- Die EXE ist noch **nicht signiert** (siehe unten).
- **Signaturschlüssel des Selbst-Updates:** Wer den privaten Schlüssel (Secret `UPDATE_SIGNING_KEY` der GitHub-Umgebung `release`) hat, kann Updates für alle installierten Agenten ausliefern. Gerät er in falsche Hände: neuen Schlüssel erzeugen, Secret ersetzen, neuen öffentlichen Schlüssel in `update-signing-key.pub` committen, neue Version veröffentlichen und **auf allen PCs einmal von Hand installieren** – ältere Versionen vertrauen weiter dem alten Schlüssel ([docs/ota-einrichten.md](docs/ota-einrichten.md)).

## Smart App Control & Signierung

Auf PCs mit aktivem **Smart App Control** (Windows 11, Neuinstallation) werden unsignierte Programme blockiert – auch diese EXE. Es gibt dafür keine Ausnahmeliste.

| Situation | Ergebnis |
|---|---|
| PC **ohne** Smart App Control | Läuft. SmartScreen warnt beim ersten Start → *Weitere Informationen → Trotzdem ausführen*. |
| PC **mit** Smart App Control | Wird blockiert, solange die EXE nicht signiert ist. |

Status prüfen: *Windows-Sicherheit → App- & Browsersteuerung → Smart App Control*.

**Lösung:** die EXE mit einem Code-Signing-Zertifikat einer von Microsoft anerkannten Zertifizierungsstelle signieren (OV-Zertifikat, auch für Privatpersonen erhältlich). In `.github/workflows/build.yml` ist dafür bereits ein Platz vorgesehen.

## Linux (Ubuntu)

**Stand:** Fenster, Symbol im Infobereich und Kommandozeile – wie unter Windows. Getestet mit Ubuntu 24.04.
Abwandlungen mit apt (Linux Mint, Pop!_OS, Zorin, Kubuntu) sollten genauso laufen. macOS folgt später
(siehe Issue #16).

**Quellen:** apt (Systempakete), Snap und Flatpak – jeweils nur, wenn sie installiert sind. Flatpak-Apps
für alle Benutzer brauchen Rootrechte, Flatpak-Apps nur für den eigenen Benutzer nicht.

**Installieren:** Ab Version 0.4.8 hängt das Paket `update-agent_<version>_amd64.deb` mit seiner
`.sha256`-Datei an jedem [Release](https://github.com/dytonpictures/update-agent/releases). Ab 0.4.11 gibt es
dazu `update-agent_<version>_arm64.deb` für ARM-Rechner (zum Beispiel Raspberry Pi 4/5 mit 64-Bit-Ubuntu oder
Ubuntu auf ARM-Servern). Zwischenstände gibt es unter *Actions → Linux-Build → Artifacts*. Ab 0.4.11
aktualisiert sich der Agent danach selbst und wählt dabei das Paket für den eigenen Prozessor
(siehe unten, „Neue Versionen des Agenten“).

```bash
sha256sum -c update-agent_0.5.0_amd64.deb.sha256   # auf ARM: ..._arm64.deb.sha256
sudo apt install ./update-agent_0.5.0_amd64.deb    # auf ARM: ..._arm64.deb
```

Danach steht **Update-Agent** im Startmenü (Anwendungen). Ab der nächsten Anmeldung startet das Symbol im
Infobereich von selbst.

**Fenster:** Links die Navigation, rechts die Updates – nach Quelle gruppiert, alle angehakt. Ein Klick auf
„… installieren“ installiert die angehakten Updates. Für System-Updates fragt Ubuntu einmal nach dem Passwort.
Rechtsklick auf ein Update → „Nie aktualisieren“. Schließt man das Fenster, läuft der Agent im Infobereich weiter.

**Symbol im Infobereich** sucht nach den unter *Allgemein* gewählten Regeln (standardmäßig alle sechs Stunden
im Netzbetrieb) und meldet neue Updates. Menü: Status, Update-Agent öffnen, Jetzt suchen, Alle Updates
installieren, Beenden. Abschalten im Fenster unter *Allgemein → Beim Anmelden im Infobereich starten*.
Unter GNOME braucht es dafür die Erweiterung „AppIndicator“ (bei Ubuntu schon dabei).

**Kommandozeile:**

```bash
update-agent              # Fenster (ohne grafische Sitzung: wie update-agent check)
update-agent check        # verfügbare Updates anzeigen
update-agent update       # anzeigen, nachfragen, installieren
update-agent update --yes # ohne Rückfrage
update-agent tray         # nur das Symbol im Infobereich
update-agent self-update  # neue Version des Agenten installieren (--check: nur prüfen)
update-agent channel      # Update-Kanal anzeigen; sudo update-agent channel stable|beta|early-access ändert ihn
sudo update-agent agent-auto-update on|off   # neue Agent-Versionen bei den automatischen Updates
```

**Neue Versionen des Agenten** (ab 0.4.11, wie unter Windows): Nach jeder Suche schaut der Agent im
öffentlichen Release nach einer neuen Version. Gibt es eine, steht im Fenster „Neue Version … ist da“ mit
dem Knopf *Jetzt aktualisieren* (fragt nach dem Passwort), das Symbol im Infobereich meldet sie einmal.
Sind die automatischen Updates an, installiert der systemd-Timer sie ohne Rückfrage – abschalten im Fenster
unter *Allgemein → Update-Agent automatisch aktualisieren* (fragt nach dem Passwort, gilt für alle) oder mit
`sudo update-agent agent-auto-update off`. Unter *Allgemein* wählst du Stabil, Beta oder Early Access. Installiert wird nur, was mit dem
eingebauten Schlüssel signiert ist (`manifest-linux.json`), neuer ist und Größe und SHA256 aus dem Manifest
hat. Der Teil mit Rootrechten lädt und prüft alles selbst. Fenster und Symbol starten danach von selbst
mit der neuen Version neu. Die Kanalwahl steht in `/etc/update-agent/system.json`.

**Rootrechte:** Gesucht wird ohne Rootrechte. Zum Installieren startet sich der Agent über `pkexec` neu,
das nach dem Passwort fragt (wie die UAC-Abfrage unter Windows). Ohne `pkexec` geht `sudo update-agent update`.
Das klappt nur mit der installierten Datei `/usr/bin/update-agent` (gehört root). Eine Kopie im
Benutzerordner bekommt nie Rootrechte. Der Teil mit Rootrechten sucht selbst noch einmal und installiert
nur Pakete, die dabei wirklich veraltet sind.

**Automatische Updates** (systemd-Timer, wöchentlich sonntags gegen 3 Uhr, verpasste Termine werden
nachgeholt). Im Paket enthalten, aber aus. Einschalten im Fenster unter *Automatisch installieren* oder:

```bash
sudo systemctl enable --now update-agent.timer
systemctl list-timers update-agent.timer   # nächster Termin
```

**Einstellungen:** `/etc/update-agent/config.json` gilt für alle, auch für die automatischen Updates.
`~/.config/update-agent/config.json` gilt nur für den eigenen Benutzer (Fenster, Infobereich, Kommandozeile)
und kann nur zusätzlich ausschließen. Das Fenster schreibt dorthin (Ausschlüsse, Snap/Flatpak einbeziehen).

```json
{ "exclude": ["firefox", "org.gimp.GIMP"], "disable_snap": false, "disable_flatpak": false,
  "disable_agent_auto_update": false }
```

**Log:** `/var/log/update-agent.log` (mit Rootrechten) bzw. `~/.local/state/update-agent/update-agent.log`.

## Bauen

Smart App Control blockiert auch lokale Rust-Builds (Cargo erzeugt und startet unsignierte Hilfsprogramme). Deshalb wird **in der Cloud** gebaut:

- Jeder Push auf `main` startet den Workflow **Build** (`.github/workflows/build.yml`): CI → parallele Windows- und Linux-Builds → EXE- und DEB-Artefakte.
- Ein Tag `vX.Y.Z` oder `vX.Y.Z-early` auf einem Commit aus `main` erstellt nach den Prüfungen eine GitHub-Vorabversion:

  ```powershell
  git tag v0.1.0
  git push origin v0.1.0
  ```

**Debug-Build zum Ausprobieren:** Über *Actions → Debug-Build → Run workflow* entsteht eine Debug-Fassung (`.github/workflows/debug-build.yml`). Download unter dem
Lauf → *Artifacts* → `update-agent-debug`. Sie schreibt ein ausführliches Protokoll
(`Daten\<SID>\update-agent-debug.log`: jeder gestartete Prozess mit Argumenten, Dauer,
Exit-Code und Ausgabe, PowerShell-Skripte, Aufgaben, Tray-Aktionen), zeigt mit **F12** ein Diagnose-Fenster
(Bilder pro Sekunde, Zustand, letzte Protokollzeilen) und bringt Debug-Symbole (`.pdb`) für WinDbg oder
Visual Studio mit. `update-agent-debug.exe --version` zeigt `…+debug`. Dieser Build wird **nie** als
Release veröffentlicht und nie per Selbst-Update verteilt.

**Lokal bauen** (nur auf PCs ohne Smart App Control):

```powershell
cargo test
cargo build --release
# Ergebnis: target\release\update-agent.exe
```

## Projektstruktur

```
src/
├── main.rs           wählt nur die Plattform
├── kern/             Gemeinsam für Windows und Linux
│   ├── ota.rs        Signiertes Manifest (Ed25519), Wahl x64/ARM64, Laden über curl
│   ├── icon.rs       Programmsymbol (Schild), PNG-Encoder, Windows-Ressource fürs EXE-Symbol (auch von build.rs genutzt)
│   ├── text.rs       Textbausteine (Mehrzahl „1 Update / 3 Updates“, Hinweis zur Windows-Abfrage)
│   ├── version.rs    Versionen vergleichen
│   ├── update.rs     Ein Update und seine Quelle (Begriffe: `GLOSSARY.md`)
│   ├── quelle.rs     Schnittstelle jeder Quelle (suchen, installieren)
│   ├── ablauf.rs     Gemeinsamer Ablauf: alle Quellen suchen, Auswahl installieren, Bericht
│   ├── ausschluss.rs Ausschlüsse; bearbeitbare Liste mit Mehrfachauswahl und Rückgängig
│   ├── kanal.rs      Update-Kanal (Stabil, Beta, Early Access)
│   ├── konfig.rs     Versionierte Systemkonfiguration und atomare JSON-Speicherung
│   ├── suche.rs      Regeln und Zeitfenster für die Hintergrundsuche
│   ├── verlauf.rs    Filter, Rotation und Export der Protokolle
│   ├── ansicht.rs    Gemeinsame Navigation und Suchstatus
│   └── rollback.rs   Rückweg nach einem fehlerhaften Agent-Update (Entscheidung, Sperrliste)
├── win/              Windows
│   ├── engine.rs     Quellenwahl, Paketaufträge und Diagnose
│   ├── regeln.rs     Bedingungen für geplante Installationen
│   ├── cli.rs        Kommandozeile (clap) und Ablauf von check/update
│   ├── quellen/      Woher Updates kommen
│   │   ├── apps.rs       Gemeinsame Paketliste aus winget + Chocolatey, Duplikat-Erkennung
│   │   ├── winget.rs     winget aufrufen und Tabellenausgabe parsen
│   │   ├── choco.rs      Chocolatey erkennen, `choco outdated -r` parsen, Pakete aktualisieren
│   │   ├── office.rs     Microsoft 365/Office: Registry, Release-Feed, OfficeC2RClient
│   │   └── winupdate.rs  Windows Update über die COM-API (via PowerShell)
│   ├── system/       Zugriff auf Windows
│   │   ├── sys.rs        Sichere Pfade, Prozesse mit Zeitlimit, Installations-Sperre, Admin-Prüfung, UAC-Start
│   │   ├── ps.rs         PowerShell-Hilfen (Skripte ausführen, Neustart planen)
│   │   ├── restore.rs    Wiederherstellungspunkt vor Updates mit Adminrechten
│   │   ├── autostart.rs  „Mit Windows starten“ über den Run-Schlüssel (HKCU)
│   │   └── notify.rs     Windows-Benachrichtigungen (Toasts)
│   ├── agent/        Der Update-Agent selbst
│   │   ├── installer.rs  Selbstinstallation, Apps & Features, Deinstallation
│   │   ├── selfupdate.rs Agent-Update: Prüfen, Laden, Installieren (Klick, `self-update`, geplanter Task)
│   │   ├── schedule.rs   Geplanter Task über schtasks (Aufgabendefinition als XML)
│   │   ├── elevated.rs   Admin-Teil der Oberfläche (eine UAC-Abfrage für Chocolatey/Windows Update)
│   │   ├── report.rs     Fehlerberichte mit Vorschau, privatem Versand oder GitHub-Entwurf
│   │   └── debug.rs      Nur im Debug-Build (`--features debug-tools`): ausführliches Protokoll, Diagnose-Fenster (F12)
│   ├── daten/ablage.rs   Datenpfade, private Ordner und Übernahme alter Dateien
│   ├── daten/store.rs    Einstellungen, Zustand und Log mit Rotation
│   └── fenster/
│       ├── gui.rs        Oberfläche (egui/eframe): Zustand, Aufgaben, Einzelinstanz
│       ├── gui/pages.rs  Navigation (Baum) und Seiten, Installations-Dialog
│       └── tray.rs       Tray-Symbol mit Schnellmenü (Status, installieren, einzeln aktualisieren)
└── linux/            Linux (Ubuntu): eigener Teil, Windows-Dateien werden dort nicht gebaut
    ├── mod.rs            Befehle, Suche, Installation, Root-Teil (`elevated-update`), Einstellungen, Log
    ├── quellen/          apt.rs, snap.rs, flatpak.rs: je eine Paketquelle (Ausgabe lesen, aktualisieren)
    ├── system/proc.rs    Feste Pfade, Prozesse mit Zeitlimit, pkexec, Sperren, Akkubetrieb, Benachrichtigungen
    ├── agent/
    │   ├── autostart.rs  Autostart des Symbols nach XDG-Regel (pro Benutzer abschaltbar)
    │   └── selfupdate.rs Selbst-Update (signiertes Linux-Manifest, Root-Teil `install-verified`, Kanal, Neustart)
    └── fenster/
        ├── gui.rs        Fenster (egui), gleicher Aufbau wie unter Windows, Einzelinstanz über Socket
        └── tray.rs       Symbol im Infobereich (eigener Prozess, GTK/AppIndicator), Hintergrundsuche
packaging/linux/  systemd-Dienst und -Timer, Startmenü- und Autostart-Eintrag, build-deb.sh (baut das .deb-Paket)
```

## Bekannte Einschränkungen

- **winget-Ausgabe:** winget hat für `upgrade` keine maschinenlesbare Ausgabe; die Tabelle wird anhand der Spaltenpositionen gelesen. Das funktioniert sprachunabhängig, kann aber bei sehr ungewöhnlichen Programmnamen danebenliegen.
- **Duplikat-Erkennung** zwischen winget und Chocolatey ist eine Heuristik über Paketnamen und erkennt nicht jedes Paar.
- **Downgrades** hängen vom jeweiligen Installer ab – manche Programme verweigern eine ältere Version über eine neuere. Dann hilft nur Deinstallieren und die gewünschte Version neu installieren.
- **Treiber** aus Windows Update werden bewusst nicht installiert.
- **Geplanter Task** läuft nur, solange du angemeldet bist.
- **Signierung** fehlt noch (siehe oben).
