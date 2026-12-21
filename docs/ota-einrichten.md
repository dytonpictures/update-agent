# Selbst-Update (OTA) einrichten

Der Agent aktualisiert sich aus den Releases dieses öffentlichen Repositories. Jedes Release enthält ein
`manifest.json` mit einer Ed25519-Signatur (`manifest.sig`). Der Agent installiert nur, was mit dem in die
EXE eingebauten öffentlichen Schlüssel (`update-signing-key.pub`) geprüft werden kann. Solange diese Datei
leer ist, meldet der Agent „Agent-Updates sind in diesem Build nicht eingerichtet“, und die Pipeline
erstellt kein Release.

Diese Schritte sind **einmalig**. Der private Schlüssel gehört nur in das GitHub-Secret: nie ins Repository,
nie in ein Ticket oder einen Chat, nie in ein Log.

## 1. Repository öffentlich

Erledigt (*Settings → General → Danger Zone → Change repository visibility → Public*). Der Agent lädt ohne
Anmeldung von `https://github.com/dytonpictures/update-agent/releases/latest/download/…`.

## 2. Schlüsselpaar erzeugen

1. Nach dem Merge auf `main` läuft der Workflow **Build**. Auf GitHub: *Actions → Build →* den Lauf auf
   `main` öffnen *→ Artifacts → update-agent* herunterladen und entpacken.
2. In PowerShell im entpackten Ordner:

   ```powershell
   .\update-agent.exe gen-signing-key --out "$env:USERPROFILE\Desktop\agent-schluessel"
   ```

   Das legt zwei Dateien an und gibt nur den öffentlichen Schlüssel aus:
   - `signing-key.secret.txt`: der **private** Schlüssel
   - `signing-key.pub.txt`: der öffentliche Schlüssel

   Blockiert Smart App Control die EXE, den Befehl auf einem PC ohne Smart App Control ausführen.

## 3. Privaten Schlüssel als Secret anlegen

1. Auf GitHub: *Settings → Environments → release → Environment secrets → Add secret*. Die Umgebung
   `release` gilt nur für Tags `v*`; der Release-Lauf wartet dort, bis ein Maintainer ihn bestätigt.
   Kein *Repository secret* anlegen – das könnte jeder Workflow auf jedem Branch lesen.
2. Name: `UPDATE_SIGNING_KEY`, Wert: der Inhalt von `signing-key.secret.txt` (eine Zeile).
3. Den Schlüssel zusätzlich an einem sicheren Ort aufbewahren (z. B. im Passwort-Manager). GitHub zeigt
   Secrets nie wieder an. Geht er verloren, ist ein Schlüsselwechsel nötig (unten).
4. `signing-key.secret.txt` danach löschen.

## 4. Öffentlichen Schlüssel committen

Den Inhalt von `signing-key.pub.txt` (eine Zeile, Base64) in die Datei `update-signing-key.pub` im
Repository schreiben, committen und auf `main` pushen. Ab diesem Build ist der Schlüssel in der EXE.

## 5. Version veröffentlichen

```powershell
git tag v0.4.5
git push origin v0.4.5
```

Die Pipeline baut x64, ARM64 und das Linux-Paket, erzeugt `manifest.json` (Windows) und
`manifest-linux.json` (Linux), signiert beide mit demselben Secret und prüft die Signaturen mit dem
eingebauten öffentlichen Schlüssel. Das Linux-Manifest ist getrennt, weil ältere Windows-Agenten ein
Manifest mit unbekannten Dateien ablehnen. Passt eines nicht, bricht sie **vor** dem Release ab:

- „Secret UPDATE_SIGNING_KEY fehlt“: Schritt 3.
- Der Release-Job wartet („Waiting for review“): im Lauf auf *Review deployments* klicken und `release` bestätigen.
- „verify-manifest fehlgeschlagen“: `update-signing-key.pub` passt nicht zum Secret (Schritt 4 prüfen).

Danach den Tag löschen (`git push --delete origin v0.4.5`), den Fehler beheben und neu taggen.

Das Release entsteht als **Vorabversion**: Agenten laden nur `releases/latest` und sehen es noch nicht.
Nach dem Ausprobieren auf GitHub freigeben („Set as a pre-release“ abwählen, „Set as the latest release“
anhaken). Bis dahin lässt es sich samt Tag gefahrlos löschen.

**Wichtig für bestehende PCs:** Versionen bis 0.4.0 kennen das neue Verfahren noch nicht. Auf diesen PCs
0.4.5 einmal über das alte Selbst-Update (GitHub CLI) oder von Hand installieren (README, „Auf einem
anderen PC installieren“). Ab 0.4.5 geht es dann ohne GitHub CLI weiter.

## Schlüsselwechsel

Nötig, wenn der private Schlüssel verloren geht oder in falsche Hände geraten sein könnte.

1. Schritte 2–4 mit einem neuen Schlüsselpaar wiederholen (Secret überschreiben).
2. Neue Version veröffentlichen (Schritt 5).
3. **Auf jedem PC diese Version einmal von Hand installieren.** Bereits installierte Agenten vertrauen nur
   dem alten Schlüssel: Sie nehmen die neue Version nicht an, aber eben auch keine, die mit dem alten
   (womöglich gestohlenen) Schlüssel signiert ist, solange Sie nichts mehr damit signieren.

Wurde der alte Schlüssel gestohlen, kann der Dieb damit Updates für Agenten mit dem alten Schlüssel
signieren. Er muss sie aber auch über dieses Repository ausliefern können. Deshalb zusätzlich den Zugang
zum GitHub-Konto prüfen (Passwort, Zwei-Faktor, Tokens).
