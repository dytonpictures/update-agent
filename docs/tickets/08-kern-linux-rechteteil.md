# 08: Linux-Rechteteil über den Kern

**Was gebaut wird:** Updates mit Rootrechten werden über die gemeinsame Regel bestätigt und installiert.

**Blockiert durch:** 07 (Linux-Kommandozeile vollständig über den Kern)

**Status:** in Arbeit (Pull Request offen, wartet auf Durchsicht durch einen Maintainer: Rootrechte)

- [x] Der Rechteteil installiert nur, was eine frische Suche bestätigt (Test: `kern::ablauf::bestaetigen`)
- [x] Er liest nur Einstellungen, die ein Admin ändern kann (unverändert: `Config::read(SYSTEM_CONFIG)`)
- [x] Befehle und Ergebniszeile sind unverändert
- [x] Abgebrochene Passwortabfrage zählt nicht als Fehler (Test an `proc::root_cancelled`)
- [ ] Auf Ubuntu mit `pkexec` ausprobiert (Fenster: „Alle installieren“, Passwort abbrechen)
