"""Tag und Versionsabschnitt vor dem Release prüfen."""
import os
import re
import tomllib
from pathlib import Path

version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or os.environ["GITHUB_REF_NAME"] not in (f"v{version}", f"v{version}-early"):
    raise SystemExit(f"Erwarteter Release-Tag: v{version} oder v{version}-early")

sections = re.split(r"^## +", Path("CHANGELOG.md").read_text(encoding="utf-8"), flags=re.M)[1:]
notes = []
for section in sections:
    title, _, body = section.partition("\n")
    if title.split() and title.split()[0] in (version, f"[{version}]"):
        notes.append(body.strip())
if len(notes) != 1 or not notes[0]:
    raise SystemExit(f"Genau ein gefüllter CHANGELOG-Abschnitt für {version} erforderlich")
Path("release-notes.md").write_text(notes[0] + "\n", encoding="utf-8")
