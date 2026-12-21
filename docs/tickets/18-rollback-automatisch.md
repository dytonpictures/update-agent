# 18: Rückweg automatisch, wenn die neue Version nicht startet

**Was gebaut wird:** Startet die neue Agent-Version nicht, nimmt sich der Rechner nach einigen Läufen von Task bzw. Timer selbst auf die gesicherte Version zurück.

**Blockiert durch:** 17 (Rückweg nach einem fehlerhaften Agent-Update)

**Status:** bereit (nicht Teil von 0.4.9)

Offen und vorab zu klären (eigener Plan, sicherheitsrelevant):
- Die neue Version schreibt beim ersten gelungenen Start eine Marke (`kern::rollback::Zustand::gestartet_ok`). Wer zählt die Fehlversuche (`fehlversuche`, Grenze `GRENZE_FEHLVERSUCHE`) und wo liegt der Zähler? Nur dort, wo kein Standardbenutzer schreiben kann.
- Task und Timer rufen heute die installierte Datei auf. Der Wächter muss mit der gesicherten, geprüften Datei laufen, ohne dass der Task Programme aus nicht geschützten Orten startet (Windows: nur aus `Program Files\UpdateAgent\`).
- Was gilt als „gestartet“ (Fenster, Tray, Kommandozeile)?

- [ ] Plan unter `docs/superpowers/plans/` geschrieben und von einem Maintainer gelesen
- [ ] Start-Marke und Fehlversuch-Zähler an geschützten Orten
- [ ] Wächter in Task (Windows) und Timer (Linux) mit Entscheidung aus `kern::rollback::entscheiden`
- [ ] Auf Windows-PC und Ubuntu mit absichtlich kaputter Version ausprobiert
