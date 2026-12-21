# 14: Release-Ablauf härten

**Was gebaut wird:** Ein falscher Tag bricht nach wenigen Sekunden ab, und in signierte Dateien fließt nichts Ungeprüftes ein.

**Blockiert durch:** 13 (Alte Typen und Abläufe entfernen)

**Status:** bereit

- [ ] Alle Actions sind auf feste Commits gepinnt
- [ ] Release-Builds nutzen keinen Cache
- [ ] Ein erster Job prüft: Tag liegt auf `main`, passt zur Version, CHANGELOG-Abschnitt vorhanden
