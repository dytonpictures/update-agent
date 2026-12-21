# Release

1. Version in `Cargo.toml` erhöhen.
2. Abschnitt `## X.Y.Z` in `CHANGELOG.md` schreiben; Aufbau und Stil stehen im Kopf der Datei. Er wird zu den Release-Notizen, zu `notes` im Manifest und zu „Was ist neu?“ im Agenten (`pages::notes_lines` zeigt nur Überschriften und Punkte, keine Emojis).
3. Notizen von einem Maintainer gegenlesen lassen: Sie werden signiert und sind danach fest.
4. Tag `vX.Y.Z` pushen.

## Vorabversion und „latest“

Jedes Release entsteht als **Vorabversion**. Agenten laden nur `releases/latest` (Ausnahme: Beta-Kanal), also geht eine Version erst an alle, wenn sie auf GitHub als „latest“ freigegeben wird. Bis dahin lässt sie sich gefahrlos löschen; danach lässt sich nichts zurückholen, nur mit einer höheren Version überholen.

## Pipeline (`.github/workflows/build.yml`)

Tests, Release-Build für x64 und ARM64 (immer `--locked`), Linux-Paket, je eine SBOM (CycloneDX, `cargo-cyclonedx`) für Windows und Linux. Der Job `release` signiert beide Manifeste und legt alles in einem Schritt ans Release; nur er hat Schreibrechte. Abbruch, wenn Tag und `Cargo.toml`-Version nicht übereinstimmen, der CHANGELOG-Abschnitt fehlt oder ein Manifest nicht signiert oder geprüft werden kann (`../ota-einrichten.md`).
