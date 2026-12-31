# Selbst-Update (OTA)

Code: `win/agent/selfupdate.rs`, `kern/ota.rs`, `linux/agent/selfupdate.rs`. Quelle sind die öffentlichen Releases dieses Repos, ohne Anmeldung. Einrichtung und Schlüsselwechsel: `../ota-einrichten.md`.

## Invarianten

- Installiert wird nur, was ein signiertes Manifest beschreibt und eine **höhere** Version hat. Ein leerer eingebauter Schlüssel `update-signing-key.pub` heißt `NotConfigured`: nie installieren.
- Der Teil mit Admin- oder Rootrechten (`install-verified`) lädt und prüft das Manifest **selbst**. Nie eine Prüfsumme oder Version vom Aufrufer übernehmen, nie die Temp-Datei elevated starten.
- Der Kanal (`kern::kanal::Kanal`) kommt nur aus einer Datei, die allein ein Admin ändern kann. „Beta“ gibt mehr frei, darf also nie aus Benutzerordnern (`%APPDATA%`) kommen.
- Die Einstellung `disable_agent_auto_update` darf nur abschalten.
- Der private Schlüssel liegt nur im Secret `UPDATE_SIGNING_KEY`; die CI signiert mit `sign-manifest` und prüft mit `verify-manifest`.

## Windows

`ota.rs` lädt `manifest.json` + `manifest.sig` über `curl.exe` aus System32 (nur HTTPS, Größenlimit), prüft die Ed25519-Signatur und wählt per `IsWow64Process2` die x64- oder ARM64-Datei. Die EXE muss Größe und SHA256 aus dem Manifest haben.

Wege:
1. **Geplanter Task** (`update --quiet`, Admin, installierte Kopie) lädt direkt nach `Program Files\UpdateAgent\update-agent.new.exe` und installiert ohne Rückfrage, außer `disable_agent_auto_update`.
2. **Klick oder `self-update` ohne Admin:** Laden in einen nicht vorhersagbaren Temp-Ordner, dann startet **die installierte, geschützte Kopie** per UAC `install-verified --from …`. Sie liest den Kanal aus `system.json` (vor der Migration aus `kanal.txt`), prüft die Version (`selfupdate::expected_entry`), kopiert nach `update-agent.new.exe`, prüft dort Größe und SHA256 und tauscht die EXE im Programmordner aus. Der Aufrufer hält über `--keep-pid` die `WorkLock`.

Nach einem Update durch den Task startet sich die GUI selbst neu (Tray-Timer alle 10 min und nach jeder Suche, `gui::should_restart`, nur wenn nichts läuft) und meldet „von A auf B“ über `state.json → last_version`.

**Kanal** wird über `update-agent channel stable|beta|early-access` mit Administratorrechten gesetzt. Stabil liest `releases/latest`. Beta berücksichtigt auch reguläre Vorabversionen, Early Access zusätzlich Tags mit `-early`. Die Auswahl erfordert Manifest und Signatur für die Plattform. Der Agent prüft die signierte Produktkennung und die numerische Version gegen den gewählten Tag.

## Linux

Wie unter Windows, mit diesen Unterschieden:
- Eigenes signiertes `manifest-linux.json` (Produkt `update-agent-linux`, gleicher Schlüssel). Es bleibt getrennt, weil ältere Windows-Agenten unbekannte Dateien ablehnen – nie ins Windows-Manifest packen.
- Das Manifest nennt je ein Paket für `amd64` und `arm64` (Dateiname `update-agent_<Version>_<Architektur>.deb`). Der Agent nimmt nur das Paket seines Prozessors (`ota::linux_arch`); fehlt es, bricht das Update ab. Andere Architekturen lehnt die Prüfung des Manifests ab.
- `install-verified` legt das Paket nach `/var/cache/update-agent/` (root, 0700) und installiert per `apt-get install <absoluter Pfad>`.
- Kanal aus `/etc/update-agent/system.json`. Nur wenn die Datei fehlt, wird noch die bisherige `kanal.txt` im selben Ordner gelesen.
- Der Timer aktualisiert ohne Rückfrage, außer `disable_agent_auto_update` (nur in `/etc`, Fenster „Allgemein“ schaltet es und den Kanal per pkexec `agent-auto-update on|off` / `channel`).
- Fenster und Tray starten neu, wenn `/proc/self/exe` „(deleted)“ meldet.

## Verteilung und Rückweg ab 0.5.0

Die Workflow-Variable `OTA_ROLLOUT` gibt den Anteil von 0 bis 100 für beide signierten Manifeste vor. Ohne Variable gilt 100. Die Zuordnung erfolgt lokal aus Gerätekennung und Tag. Eine Änderung der Variable beeinflusst nur neu erzeugte Manifeste. Ältere Clients unterstützen diese Steuerung noch nicht. Sie ist kein Zugriffsschutz.

Ein Download hat bis zu drei Versuche innerhalb desselben Zeitlimits. Nur der zweite setzt eine Teildatei aus diesem Lauf fort. Die Startprüfung kontrolliert die Ausgabe von `--version`. Sie testet weder das Fenster noch alle Paketquellen.

Windows behält die vorherige EXE und ihre Prüfdaten im geschützten Programmordner. Die Rückkehr prüft beide Dateien gegen die gesicherten Hashes. Linux speichert nach erfolgreicher Installation `letztes.deb` und `letztes.json` im geschützten Cache. Ohne passende Sicherung ist kein automatischer Rückweg möglich. Zurückgenommene Versionen stehen in `gesperrte-versionen.json` neben der Systemkonfiguration.
