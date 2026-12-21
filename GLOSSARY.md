# Update-Agent

Bündelt die Updates eines PCs aus mehreren Quellen und installiert sie, unter Windows und Linux.

## Language

**Update**:
Eine verfügbare neue Version eines Programms oder Bestandteils aus genau einer Quelle. Es kann optional sein; dann ist es nie vorausgewählt.
_Avoid_: Upgrade, Pkg, Paket (für das Angebot)

**Quelle**:
Ein Weg, über den Updates gefunden und installiert werden: winget, Chocolatey, Office, Windows Update, apt, Snap, Flatpak.
_Avoid_: Paketquelle, Source, Provider

**Fund**:
Alles, was eine Suche ergeben hat: die Updates und die Fehler einzelner Quellen.
_Avoid_: Found, Suchergebnis

**Auswahl**:
Die Updates aus einem Fund, die installiert werden sollen.
_Avoid_: Selection, Request

**Ergebnis**:
Was aus einem einzelnen Update der Auswahl wurde: fertig, Neustart nötig oder fehlgeschlagen mit Grund.
_Avoid_: Installed, Outcome

**Bericht**:
Die Ergebnisse eines ganzen Installationslaufs.
_Avoid_: Report, RootResult, Fehlerbericht (das ist die Meldung an das Projekt)

**Ausschluss**:
Ein Programm, das nie aktualisiert werden soll.

**Rechteteil**:
Der Teil eines Installationslaufs, der Administrator- oder Rootrechte braucht.
_Avoid_: Admin-Teil, Root-Teil

**Bestätigen**:
Der Rechteteil prüft mit einer eigenen, frischen Suche, dass ein angefragtes Update wirklich ansteht.
