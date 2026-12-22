# 20: Update-Kanal als Auswahl in der Oberfläche

**Was gebaut wird:** Unter „Allgemein“ wählt man den Update-Kanal aus einer Liste statt über einen Schalter. Heute gibt es „Stabil“ und „Beta“; weitere Kanäle lassen sich später ohne neue Oberfläche ergänzen.

**Blockiert durch:** 09 (Linux-Fenster über den Kern), 12 (Windows-Fenster über den Kern)

**Status:** Kern-Teil fertig (`kern::kanal::Kanal` mit Liste, Anzeigename, Lesen und Schreiben der Kanal-Datei, mit Tests); Windows und Linux nutzen ihn bereits zum Lesen.

- [x] `Kanal` im Kern; Windows und Linux lesen den Kanal darüber
- [ ] Auswahlliste im gemeinsamen Fenstermodul (nach `Kanal::alle()`)
- [ ] Der Kanal bleibt nur mit Adminrechten änderbar und kommt nur aus dem geschützten Ort (`docs/entwicklung/selbst-update.md`, Invarianten)
- [ ] Auf Windows-PC und Ubuntu ausprobiert
