# 06: Erster Durchstich: Linux sucht apt-Updates über den gemeinsamen Kern

**Was gebaut wird:** `check` zeigt apt-Updates wie bisher, aber über die gemeinsame Quelle und den gemeinsamen Ablauf. Die alten Wege bleiben daneben bestehen.

**Blockiert durch:** 05 (Code nach Plattform und Aufgabe ordnen (nur verschieben))

**Status:** erledigt (`check` auf Ubuntu ohne anstehende apt-Updates verglichen)

- [ ] Ausgabe von `check` ist unverändert
- [ ] Ein Test mit einer Testquelle zeigt: Fehler einer Quelle stoppt die anderen nicht, Ausgeschlossenes fehlt
