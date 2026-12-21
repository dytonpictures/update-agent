# 01: Signaturschlüssel und Repository absichern

**Was gebaut wird:** Den Schlüssel erreicht nur noch der Release-Lauf zu einem Versions-Tag, nach Bestätigung durch einen Maintainer. Den Schlüssel trägt der Maintainer selbst ein; er kommt nie in den Chat, ins Repo oder ins Log.

**Blockiert durch:** Nichts, kann sofort beginnen

**Status:** in Arbeit – Umgebung und Regeln stehen; `build.yml` und der Umzug des Schlüssels fehlen

- [ ] Der Maintainer hat den privaten Schlüssel noch selbst (Datei oder Passwortmanager); ohne ihn wird das Repo-Secret nicht gelöscht
- [ ] Der Release-Job in `build.yml` nutzt die Umgebung `release`
- [ ] Der Schlüssel liegt in der geschützten Umgebung `release`, das Repo-Secret ist gelöscht
- [ ] Ein Lauf von einem Branch kann den Schlüssel nicht lesen
- [ ] `main` geht nur über PR mit grüner CI, Versions-Tags setzen nur Maintainer
