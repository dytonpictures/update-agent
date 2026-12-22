# 19: Ausschlussliste mit Mehrfachauswahl und Rückgängig

**Was gebaut wird:** Auf der Seite „Ausschlüsse“ steht eine saubere Liste (sortiert, ohne Doppelte). Man kann mehrere Programme auf einmal ausschließen oder wieder freigeben und den letzten Schritt rückgängig machen. Gleich unter Windows und Linux.

**Blockiert durch:** 09 (Linux-Fenster über den Kern), 12 (Windows-Fenster über den Kern)

**Status:** Kern-Teil fertig (`kern::ausschluss::Ausschlussliste` mit Tests); die Fenster sind noch nicht angebunden.

- [x] Logik im Kern: sauber halten, mehrere hinzufügen und entfernen, Rückgängig
- [ ] Seite „Ausschlüsse“ im gemeinsamen Fenstermodul: Liste, Mehrfachauswahl, Knopf „Rückgängig“
- [ ] Die Ausschlüsse aus `/etc` bzw. dem geschützten Ordner (Admin) bleiben davon unberührt und nur lesbar; die Liste darf weiter nur einschränken
- [ ] Auf Windows-PC und Ubuntu ausprobiert
