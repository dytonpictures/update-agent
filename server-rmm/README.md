# Update-Agent RMM (geplant)

> **Noch nicht benutzbar.** Hier liegt nur das Gerüst: ein kleiner Dienst im Docker-Container, der auf
> `/health` antwortet. Es gibt noch keine Anmeldung, keine Daten und keine Verbindung zu Agenten.

## Idee
RMM steht für *Remote Monitoring and Management*: eine zentrale Übersicht über alle PCs mit
Update-Agent – welche Updates offen sind, was fehlgeschlagen ist, welche Agent-Version läuft – und später
die Möglichkeit, Updates für viele PCs auf einmal anzustoßen.

Der Agent auf dem PC (Windows, Linux) bleibt dabei die eigentliche Anwendung. Der Server ist eine
Ergänzung für alle, die mehrere PCs betreuen.

## Sicherheitsregeln (gelten ab dem ersten echten Schritt)
- **Agenten melden sich beim Server, nie umgekehrt.** Auf den PCs wird kein Port geöffnet.
- **Nur HTTPS**, jeder Agent mit eigener Kennung und eigenem Schlüssel; der Server sieht nie Passwörter.
- **Befehle vom Server sind signiert** und nur das, was auch der Agent selbst könnte (suchen, installieren).
  Fehlende Adminrechte werden nie umgangen – der Server kann auf einem PC nichts, was dort nicht ohnehin
  erlaubt ist.
- **Datensparsam:** wie beim Fehlerbericht nur Version, offene/fehlgeschlagene Updates und eine anonyme Kennung.
- Container ohne Shell, nicht als root (`distroless`, Benutzer `nonroot`).

## Ausprobieren
```bash
docker build -t update-agent-rmm server-rmm
docker run --rm -p 8080:8080 update-agent-rmm
curl http://localhost:8080/health      # ok
```

Ohne Docker: `cd server-rmm && cargo run` (Adresse über `RMM_ADDR`, Standard `0.0.0.0:8080`).

## Stand
- Eigenes Rust-Paket ohne Abhängigkeiten, unabhängig vom Agenten im Hauptordner.
- Workflow `.github/workflows/rmm-image.yml` baut und prüft das Abbild bei Änderungen. Es wird **nicht**
  veröffentlicht (keine Registry), bis es benutzbar ist.
