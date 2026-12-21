# 15: Schnellere CI, Testdateien je Pull Request

**Was gebaut wird:** Zu jedem PR gibt es Windows- und Linux-Dateien zum Ausprobieren.

**Blockiert durch:** 13 (Alte Typen und Abläufe entfernen)

**Status:** bereit

- [ ] Jeder PR liefert Windows-Testdateien
- [ ] Je Commit läuft die CI nur einmal
- [ ] Jeder Job hat ein Zeitlimit, das .deb entsteht auf `ubuntu-24.04`, der Debug-Build nutzt `--locked`
- [ ] Laufzeiten vorher und nachher gemessen; ein PR ist spürbar schneller durchgeprüft
- [ ] Nichts wird doppelt gebaut oder getestet, ohne dass es einen Grund gibt
