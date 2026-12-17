# OTA-Selbst-Update (Version 0.5.0) – Design

Stand: 2026-12-17 · Freigegeben vom Nutzer im Chat („Ok“).

**Änderung (Entscheidung des Nutzers, 2026-12-17):** Statt eines zweiten, öffentlichen Release-Repos wird
`dytonpictures/update-agent` selbst öffentlich. Releases, Manifest und Signatur liegen im selben Release.
Ein `RELEASES_TOKEN` entfällt; die CI veröffentlicht mit dem eingebauten `github.token`. Die Sichtbarkeit
stellt der Nutzer selbst um (Settings → Danger Zone), weil der Zugang dieser Sitzung keine
Repo-Einstellungen ändern darf. Alles andere bleibt wie unten beschrieben.

## Warum

Das Selbst-Update braucht heute auf jedem PC die GitHub CLI mit Anmeldung (`gh auth login`), weil das Repo
`dytonpictures/update-agent` privat ist (`src/selfupdate.rs`). Auf den PCs, auf die der Agent verteilt wird
(Familie, Firma), ist das eine Hürde. Ohne sie bleiben alte Versionen liegen. Außerdem kommt die Prüfsumme
aus demselben Release: Sie schützt vor beschädigten Downloads, nicht vor einem manipulierten Release.
Installiert wird nur auf Klick.

Ziel ist das OTA-Prinzip: Der Agent hält sich ohne Einrichtung auf dem PC selbst aktuell. Er installiert
nur Versionen, die nachweislich aus der eigenen Build-Pipeline stammen.

## Ziele

- Kein Login und kein Zusatzprogramm auf den PCs: Prüfen und Laden über öffentliche HTTPS-Adressen.
- Jede Version ist mit Ed25519 signiert. Der öffentliche Schlüssel steckt in der EXE. Unsigniertes, falsch
  signiertes oder älteres Material wird abgelehnt (kein Downgrade über das Manifest).
- Automatisch: Ist der geplante Task eingerichtet, installiert er neue Agent-Versionen selbst, ohne Rückfrage.
- Ohne Task: Laden und Prüfen im Hintergrund, dann „Update bereit“, ein Klick installiert (eine Windows-Abfrage).
- Der Quellcode bleibt privat.
- **Prozessor-Architektur (Nachtrag 2026-12-17, Entscheidung des Nutzers „Beides“):** Neben x64 gibt es eine
  native ARM64-EXE. Jeder PC lädt die passende Datei. Ein ARM64-PC mit der x64-Version (emuliert) wechselt
  beim nächsten Update auf die native.

## Nicht-Ziele

- Authenticode-Signierung der EXE (S3, Zertifikatskosten). Bleibt separat. Die Manifest-Signatur ersetzt sie
  für das Selbst-Update, nicht für Smart App Control.
- Mehrere Kanäle (Beta/Stable), stufenweise Verteilung, Delta-Updates.
- Ein eigener Server.
- Den inneren Aufbau des Agenten überarbeiten (große Dateien aufteilen, PowerShell durch Win32 ersetzen).
  Das wird ein eigenes Projekt nach 0.5.0 (Entscheidung des Nutzers „Beides“).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es „funktioniert“)

- Eine Windows-Abfrage (UAC), die ungefragt mitten in der Arbeit aufspringt.
- Ein Weg, über den ein Standardbenutzer ohne Admin-Kennwort Code mit Adminrechten ausführt
  (CLAUDE.md, „Fehlende Adminrechte nie umgehen“). Das gilt vor allem für den Task: Er läuft erhöht und lädt
  aus dem Netz.
- Ein privater Schlüssel im Repo, im Chat oder in Logs.
- 0.4.x-PCs, die nicht mehr auf 0.5.0 kommen.

## Entscheidungen des Nutzers

1. **Quelle:** neues öffentliches Repo `dytonpictures/update-agent` nur mit fertigen Dateien.
2. **Verhalten:** automatisch installieren. Ohne Task „Update bereit“ plus Klick (Vorschlag, angenommen).
3. **Signatur:** eigene Ed25519-Signatur, öffentlicher Schlüssel in der EXE, privater als GitHub-Secret.

## Ansätze (betrachtet)

| Ansatz | Vorteil | Nachteil | Entscheidung |
|---|---|---|---|
| Öffentliches Release-Repo + signiertes Manifest | kostenlos, GitHub-CDN, Code bleibt privat | einmalig Repo und zwei Secrets einrichten | **gewählt** |
| Haupt-Repo öffentlich | am einfachsten | Quellcode öffentlich | abgelehnt |
| GitHub CLI behalten | nichts Neues | Hürde bleibt, kein OTA | abgelehnt |
| Token in der EXE | kein zweites Repo | Token für jeden auslesbar | verworfen |
| Eigener Server/Speicher | volle Kontrolle | Kosten, Pflege | verworfen |

## Aufbau

### Veröffentlichung (CI, `.github/workflows/build.yml`, bei Tag `vX.Y.Z`)

Wie bisher: Tests, Release-Build, Prüfung von Tag/Version/CHANGELOG, Release im privaten Repo (für den
Umstieg von 0.4.x über die GitHub CLI). Neu: zusätzlicher Build für ARM64
(`rustup target add aarch64-pc-windows-msvc`, `cargo build --release --target aarch64-pc-windows-msvc`,
Datei als `update-agent-arm64.exe` veröffentlicht). Die Tests laufen nur auf x64. Die CI (`ci.yml`) prüft
ARM64 zusätzlich mit Clippy. Danach:

1. `manifest.json` erzeugen, mit der frisch gebauten EXE: `update-agent.exe make-manifest --exe … --notes
   release-notes.md --out manifest.json`. Inhalt (UTF-8, ohne BOM):
   ```json
   {"product":"update-agent","version":"0.5.0","notes":"…Abschnitt aus CHANGELOG…",
    "files":[{"arch":"x64","file":"update-agent.exe","sha256":"<64 hex>","size":1234567},
             {"arch":"arm64","file":"update-agent-arm64.exe","sha256":"<64 hex>","size":1200000}]}
   ```
   `make-manifest` bekommt `--exe x64=<pfad> --exe arm64=<pfad>`. Erlaubte Paare (fest im Code):
   `x64 → update-agent.exe`, `arm64 → update-agent-arm64.exe`.
2. Signieren: `update-agent.exe sign-manifest --in manifest.json --out manifest.sig`. Den privaten Schlüssel
   liest der Befehl aus der Umgebungsvariable `UPDATE_SIGNING_KEY` (Secret, Base64 der 32 Byte Seed).
   Ausgabe: Base64 der 64 Byte Signatur über die exakten Bytes von `manifest.json`.
3. Gegenprobe in der CI: `update-agent.exe verify-manifest --in manifest.json --sig manifest.sig` mit dem
   eingebauten öffentlichen Schlüssel. Schlägt sie fehl (falscher Schlüssel), bricht das Release ab.
4. Mit `GH_TOKEN=${{ secrets.RELEASES_TOKEN }}` ein Release `vX.Y.Z` in `dytonpictures/update-agent`
   mit `update-agent.exe`, `manifest.json` und `manifest.sig` anlegen. Fehlen die Secrets, bricht der Schritt
   mit klarer Meldung ab. Das private Release ist dann schon da, und der Schritt lässt sich per
   `workflow_dispatch` nachholen.

Die Befehle `make-manifest`, `sign-manifest`, `verify-manifest` und `gen-signing-key` sind versteckt
(`#[command(hide = true)]`).

### Schlüssel

- `update-agent gen-signing-key --out <ordner>` (einmalig auf dem PC des Nutzers) schreibt
  `signing-key.secret.txt` (Base64-Seed, für das Secret) und `signing-key.pub.txt` (Base64 des öffentlichen
  Schlüssels). Er verweigert das Überschreiben vorhandener Dateien und gibt nur den öffentlichen Teil aus.
- Der öffentliche Schlüssel liegt in `update-signing-key.pub` im Repo-Wurzelordner und wird per
  `include_str!` eingebaut. Ist die Datei leer, ist OTA aus („Agent-Updates sind in diesem Build nicht
  eingerichtet“), und alles andere läuft.
- Zufall für den Seed: Crate `getrandom`. Signatur: `ed25519-dalek` (BSD-3-Clause, in `deny.toml` erlaubt).
  Hashes: `sha2` (ersetzt `Get-FileHash` über PowerShell).

### Prüfen (Agent, ohne Adminrechte und im Task)

- Adressen (fest im Code):
  `https://github.com/dytonpictures/update-agent/releases/latest/download/manifest.json` und `…/manifest.sig`.
- Laden über `sys::system_tool("curl.exe")` (Windows 10 1803+), immer mit `-q` als erstem Argument (keine
  `.curlrc` aus dem Profil), `--fail --location --silent --show-error --proto =https --proto-redir =https
  --max-time …` und für das Manifest `--max-filesize 1 MB`. Ausgabe auf stdout, in den Speicher, nie in eine
  Datei. Zeitlimit über `sys::output`.
- Prüfreihenfolge (reine Funktion `verify_manifest(json_bytes, sig_text, pubkey) -> Result<Manifest>`, mit Tests):
  Signatur gültig → JSON parst → `product == "update-agent"` → jede Datei ist ein erlaubtes Paar aus Architektur
  und Dateiname, `sha256` hat 64 hex → `version` ohne Zusatz (keine Vorabversion). Danach gilt als Update nur
  `is_newer(version, VERSION)`.
- Architektur des PCs: `IsWow64Process2` (kernel32) liefert die native Maschine (`0xAA64` → `arm64`,
  `0x8664` → `x64`), auch wenn gerade die emulierte x64-EXE läuft. Gewählt wird die passende Datei, sonst
  auf ARM64 die x64-Datei (läuft emuliert). Sonst gibt es kein Update („für diesen PC keine passende Datei“).
- Die EXE-Adresse wird aus Version und gewähltem, erlaubtem Dateinamen gebaut
  (`…/releases/download/v<version>/<file>`), nicht frei aus dem Manifest.

### Installieren

**A. Geplanter Task (`update --yes --quiet`, läuft erhöht):**
- Am Ende des Laufs, nach den Programm- und Windows-Updates, und nur wenn `running_installed()` und die
  Einstellung „Agent automatisch aktualisieren“ an ist.
- Manifest prüfen wie oben (im Speicher). Die EXE mit curl direkt nach
  `Program Files\UpdateAgent\update-agent.new.exe` laden (`--max-filesize` = `size` + Rand). Der Ordner ist
  nur für Admins beschreibbar, also gibt es kein Austauschfenster. Größe und SHA256 gegen das signierte
  Manifest prüfen, dann `installer::install_from` mit `Options::current()`, `skip_user: true` und
  `keep_pid: Some(eigene PID)`.
- **Laufende Agent-Prozesse werden dabei NICHT beendet** (neue Option `stop_running: false`): Die laufende EXE
  wird nur umbenannt (`update-agent.old.exe`). Ein laufendes Tray-Symbol läuft mit der alten Version weiter,
  bis es sich selbst neu startet (siehe C). Nur so startet die Oberfläche nicht erhöht aus dem Task.
- Ergebnis ins Log und in die Benachrichtigung („Update-Agent auf 0.5.1 aktualisiert“).

**B. Oberfläche/Tray ohne Task (oder Task aus):**
- Bei jeder Suche (alle 6 Stunden im Tray) Manifest prüfen. Bei neuer Version die EXE in einen frischen,
  nicht vorhersagbaren Temp-Ordner laden und den Hash prüfen. Dann zeigen Hinweisbalken, Tray-Eintrag und eine
  Benachrichtigung (einmal pro Version) „Update-Agent X ist bereit – installieren“.
- Klick → wie heute über `install-verified --from … --sha256 …` in der installierten, geschützten Kopie
  (eine Windows-Abfrage). Der Hash kommt aus dem signierten Manifest und wird dort im Programmordner erneut
  geprüft. Bei diesem Weg darf `stop_installed_instances` wie bisher laufen, denn der Aufrufer startet danach
  die neue Version selbst.
- Ist ein Task eingerichtet und Automatik an, zeigt die Oberfläche statt „installieren“ den Hinweis
  „wird bei den nächsten automatischen Updates installiert“, und „Jetzt installieren“ bleibt möglich.

**C. Selbst-Neustart der Oberfläche:**
- Die laufende Oberfläche prüft alle 10 Minuten (Timer im Tray) und nach jeder Suche, ob die installierte
  Version (`DisplayVersion` in HKLM) neuer ist als die eigene. Ist sie neuer und gerade nichts los (`busy`
  leer, kein Dialog offen), startet sie die installierte EXE mit `gui --tray` (sichtbar, falls das Fenster
  offen war) und beendet sich. Dabei Einzelinstanz-Sperre und Tray-Symbol vorher freigeben, wie bei
  `relaunch_installed`.

### Einstellung

`Config.disable_agent_auto_update: bool` (`#[serde(default)]`), in der Oberfläche unter *Einstellungen →
Allgemein → Agent-Updates*: „Agent automatisch aktualisieren (über die automatischen Updates)“. Sie kann nur
abschalten (S8: Benutzer-Config darf im erhöhten Task nur einschränken).

### Umstieg

- 0.4.x prüft weiter über die GitHub CLI im privaten Repo, deshalb veröffentlicht die CI dort weiterhin.
- Ab 0.5.0 wird die GitHub CLI für das Selbst-Update nicht mehr benutzt. `gh_exe`, `GH_HINT`, `GhMissing` und
  `NotLoggedIn` fallen weg.
- „Was ist neu?“ kommt aus `manifest.notes` (Manifest des installierten Release:
  `…/releases/download/v<VERSION>/manifest.json`, signiert geprüft).

## Sicherheit (Abgleich mit CLAUDE.md)

- Feste Pfade: curl nur aus System32. Ziel-URL fest im Code, nur HTTPS, auch bei Weiterleitungen.
- Zeitlimits: Manifest 2 min, EXE 10 min.
- Erhöhter Task: Er liest aus dem Netz nur signiertes Material und schreibt nur in den geschützten Ordner. Aus
  der Benutzer-Config liest er nur den Abschalter. Ein Standardbenutzer kann weder Quelle noch Schlüssel noch
  Ziel beeinflussen. `.curlrc` wird mit `-q` ignoriert. Umgebungs-Proxy oder -Zertifikate können höchstens
  Laden verhindern, nicht unterschieben (Signatur).
- Rollback-Schutz: nur `is_newer`. Ein altes, korrekt signiertes Manifest wird nie installiert.
- Kompromittiertes Release-Repo oder Token: Ohne privaten Schlüssel ist keine gültige Signatur möglich.
- Kompromittierter Signierschlüssel: Ein neuer Schlüssel geht nur über ein Update, das mit dem alten signiert
  ist. Das steht als bekannte Grenze im README.

## Fehlerfälle

- Kein Netz oder GitHub nicht erreichbar: still ins Log, beim nächsten Mal erneut. In der Oberfläche
  „Agent-Update konnte nicht geprüft werden“ (wie heute).
- Signatur falsch: Log und Verlauf „Agent-Update abgelehnt: Signatur ungültig“, nichts installiert.
- Installation im Task scheitert: Rückweg über B9 (alte EXE bleibt), Log, Benachrichtigung mit Grund.

## Tests (reine Funktionen)

- `verify_manifest`: gültig; Signatur falsch; JSON verändert; falsches `product`; unerlaubtes Paar
  Architektur/Datei; Vorabversion; kaputtes Base64. Mit einem Testschlüsselpaar aus festem Seed.
- `pick_file(manifest, native)`: arm64 nimmt arm64; arm64 ohne arm64-Eintrag nimmt x64; x64 nimmt x64;
  x64 ohne x64-Eintrag ergibt `None`.
- `make_manifest` → `sign` → `verify`, ein Rundlauf.
- URL-Bau aus der Version.
- curl-Argumente (`-q` zuerst, `--proto =https`).
- `should_restart(installed, own, busy)` für C.
- Bestehende Tests zu `is_newer` bleiben.

## Was der Nutzer einmalig tun muss (Anleitung kommt mit dem PR)

1. Öffentliches Repo `dytonpictures/update-agent` anlegen (leer).
2. Fine-grained Token nur für dieses Repo mit „Contents: Read and write“ → Secret `RELEASES_TOKEN` im
   privaten Repo.
3. Nach dem Merge das CI-Artefakt laden, `update-agent.exe gen-signing-key --out <ordner>` ausführen. Den
   Inhalt von `signing-key.secret.txt` als Secret `UPDATE_SIGNING_KEY` anlegen, danach die Datei löschen.
   `signing-key.pub.txt` mir geben oder als `update-signing-key.pub` committen.
4. Tag `v0.5.0`.

## Dem Entwickler überlassen

Struktur innerhalb von `selfupdate.rs` (ggf. ein Untermodul `ota.rs`), genaue Wortwahl der Texte (einfache
Sprache, CLAUDE.md), der Rand bei `--max-filesize`, wie der 10-Minuten-Timer in den Tray eingehängt wird.
