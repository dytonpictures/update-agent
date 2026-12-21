# 17: Rückweg nach einem fehlerhaften Agent-Update (In-place mit Sicherung)

**Was gebaut wird:** Ist eine neue Agent-Version kaputt, kommt der Rechner auf die vorherige zurück – ohne Netz und ohne dass ein Standardbenutzer etwas beeinflussen kann. Das Selbst-Update bleibt ein In-place-Update (die neue Datei ersetzt die alte am selben Ort); neu ist die Sicherung der bisherigen Version.

**Blockiert durch:** 08 (Linux-Rechteteil über den Kern), 11 (Windows-Rechteteil über den Kern)

**Status:** Kern-Teil fertig (`kern/rollback.rs`: Entscheidung, Sperrliste, Dateiformate, mit Tests); die Systeme sind noch nicht angebunden.

Entwurf:
- Vor dem Ersetzen bleibt die bisherige Version im geschützten Ordner liegen (Windows: `update-agent.previous.exe` in `Program Files\UpdateAgent\`; Linux: das zuletzt installierte `.deb` in `/var/cache/update-agent/`, nur root).
- `update-agent rollback` stellt die Sicherung wieder her. Nur mit Adminrechten (UAC bzw. `pkexec`), liest nichts aus Benutzerordnern. Linux: `apt-get install --allow-downgrades <absoluter Pfad>`.
- Danach steht die zurückgenommene Version in einer Sperrliste, die nur ein Admin ändern kann (Windows: geschützter Programmordner; Linux: `/etc/update-agent/`). Das Selbst-Update nimmt sie nicht wieder an. Die nächsthöhere Version gilt wieder.
- Die Sperrliste darf nur einschränken. Zurück geht es nie auf dieselbe oder eine neuere Version.

- [x] `kern::rollback`: `entscheiden`, `ist_gesperrt`, `mit_sperre`, `sperren_lesen`, `sperren_text`, `gueltige_version` mit Tests
- [ ] Sicherung beim In-place-Update anlegen (Windows und Linux), mit Prüfung, dass die Sicherung zur gemerkten Version passt
- [ ] Befehl `rollback` (nur mit Rechten) und Sperrliste in den Selbst-Update-Ablauf einbinden (`ist_gesperrt` vor dem Installieren)
- [ ] Auf Windows-PC und Ubuntu ausprobiert: Update, `rollback`, danach nimmt die Suche die gesperrte Version nicht wieder an
- [ ] `docs/entwicklung/selbst-update.md` und README ergänzt

Folgt als eigenes Ticket: 18 (automatische Erkennung).
