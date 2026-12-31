# CI und Auslieferung

1. PRs und Merge Queue mit denselben Tests wie main und Tags prüfen. Den wöchentlichen Sicherheitslauf erhalten.
2. Windows und Linux nach erfolgreicher Prüfung parallel bauen. Debug-Build manuell auslösen.
3. Nur Tags aus der main-Historie mit passender Version und Notizen zum geschützten Release zulassen. Artefakte vor der Signatur prüfen.
4. Workflows mit actionlint und Release-Regeln mit positiven und negativen Beispielen prüfen. Keine echten Tags oder Releases zum Testen erzeugen.
