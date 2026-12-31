# Release

1. Version in `Cargo.toml` erhöhen und `Cargo.lock` aktualisieren.
2. Abschnitt `## X.Y.Z` in `CHANGELOG.md` schreiben; Aufbau und Stil stehen im Kopf der Datei. Er wird zu den Release-Notizen, zu `notes` im Manifest und zu „Was ist neu?“ im Agenten (`pages::notes_lines` zeigt nur Überschriften und Punkte, keine Emojis).
3. Notizen von einem Maintainer gegenlesen lassen: Sie werden signiert und sind danach fest.
4. Nach erfolgreicher CI auf `main` den geprüften Commit mit `vX.Y.Z` markieren und den Tag pushen.

## Vorabversion und „latest“

Reguläre Tags `vX.Y.Z` starten als Beta. Nur die ausdrücklich als „Latest“ freigegebene reguläre Version ist stabil. `vX.Y.Z-early` bleibt eine Vorabversion mit eigener signierter Produktkennung. Für jeden neuen Build einschließlich der anschließenden Beta die numerische Version erhöhen. Der Workflow `channel.yml` meldet eine fehlerhafte Freigabe, ändert sie aber nicht. Ein gelöschtes Release entfernt keine installierte Version.

## Pipeline (`.github/workflows/build.yml`)

Tests, Release-Build für x64 und ARM64 (immer `--locked`), Linux-Paket, je eine SBOM (CycloneDX, `cargo-cyclonedx`) für Windows und Linux. Der Job `release` signiert beide Manifeste und legt alles in einem Schritt ans Release; nur er hat Schreibrechte. Abbruch, wenn Tag und `Cargo.toml`-Version nicht übereinstimmen, der CHANGELOG-Abschnitt fehlt oder ein Manifest nicht signiert oder geprüft werden kann (`../ota-einrichten.md`).

## Auslöser und Wartung

- Pull Requests und Merge Queue starten `ci.yml`. CI prüft die Workflows mit actionlint, den Rust-Code unter Windows und Linux sowie die Abhängigkeiten mit cargo-deny. Montags um 05:00 UTC läuft allein die Abhängigkeitsprüfung. Für einzelne Branches steht „Run workflow“ bereit.
- Auf `main` und bei Tags ruft `build.yml` dieselbe CI auf. Erst nach Erfolg bauen Windows und Linux parallel. Tag-Builds verzichten auf den Rust-Cache. Manuelle Builds erzeugen ausschließlich Artefakte.
- Nur ein Tag-Push darf veröffentlichen. Vor der Freigabe in der GitHub-Umgebung `release` den Commit und die Artefakte prüfen. In den Umgebungseinstellungen erlaubte Tags auf `v*` beschränken, Reviewer festlegen und `UPDATE_SIGNING_KEY` als Umgebungssecret hinterlegen. Diese Regeln werden in GitHub verwaltet.
- Rust-Version zentral in `.github/actions/rust/action.yml` pflegen. Bei actionlint-Updates die SHA256-Prüfsumme mit aktualisieren. Dependabot prüft die auf Commit-SHAs festgelegten Actions wöchentlich.

Für den Branchschutz von `main` eignet sich der Statuscheck **CI erfolgreich**. Er verlangt, dass alle vier Prüfjobs erfolgreich abgeschlossen wurden. Vor dem Aktivieren den Namen am ersten Pull Request prüfen. Die wöchentliche Prüfung hat keinen Sammelstatus.

Für die nachträgliche Aktivierung des Berichtsservers in v0.5.0 gibt es einen getrennten, manuell freizugebenden [Workflow für die signierte Projektkennung](berichte.md#server-nach-dem-build-für-v050-aktivieren).
