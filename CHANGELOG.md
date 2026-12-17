# Änderungen

Jede Version hat hier einen Abschnitt `## <Version>`. Beim Release (Tag `vX.Y.Z`) übernimmt die Pipeline
genau diesen Abschnitt als Release-Notizen – der Agent zeigt ihn nach dem Update unter „Was ist neu?“.
Fehlt der Abschnitt, bricht das Release ab.

## 0.4.0

### Neu
- **Neues Programmsymbol:** ein Schild mit Haken – in Explorer, Taskleiste, Startmenü, auf dem Desktop, im Infobereich und in Benachrichtigungen. Ein oranger Punkt zeigt verfügbare Updates.
- **Desktop-Verknüpfung:** Bei der Installation kommt „Update-Agent“ auf den Desktop, damit man ihn jederzeit von Hand starten kann (abwählbar).
- **Agent aktualisiert sich selbst:** Neue Versionen werden erkannt und auf Klick installiert – im Fenster (Hinweisbalken, *Einstellungen → Info*), im Tray-Menü, am Tray-Symbol und per Benachrichtigung. Voraussetzung: GitHub CLI installiert und angemeldet (`gh auth login`). Kommandozeile: `update-agent self-update`.
- **„Was ist neu?“:** Nach einem Update meldet der Agent „von Version A auf B aktualisiert“ und zeigt diese Notizen.
- **Wiederherstellungspunkt** vor Windows-, Chocolatey-Updates und dem geplanten Task (abschaltbar unter *Einstellungen → Allgemein → Sicherheit*).
- Die eigene Version steht jetzt in der Statuszeile.

### Besser
- **Klare Fehlergründe:** Statt „Der Installer hat einen Fehler gemeldet“ steht da z. B. „Die Anwendung wird zurzeit ausgeführt. Beenden Sie die Anwendung …“ – die offizielle Erklärung von winget bzw. der Grund von Chocolatey.
- Updates, die nur noch einen **Neustart** brauchen, zählen als erfolgreich; der Neustart-Hinweis bleibt sichtbar.
- **Deinstallation** läuft immer vollständig durch und meldet am Ende genau, was nicht geklappt hat.

### Behoben
- Nach der Installation startete die installierte Version nicht („Die Anforderung wird nicht unterstützt“, os error 50). Betraf auch winget-/Chocolatey-Updates und „Logdatei öffnen“, wenn der Agent per Doppelklick gestartet war.
- Absturz beim Klick auf **„Beenden“** (und teils anderen Einträgen) im Tray-Menü.
- Bei der Deinstallation aus der installierten Version wurde der **Programmordner nie gelöscht**.
- Nach der Deinstallation blieben ein Registry-Eintrag und ein Symbol zurück.
- Bestätigt man die UAC-Abfrage mit einem anderen Admin-Konto, landeten Autostart und Einstellungen in dessen Profil.
- `install-self` ohne `--autostart` brach auf einem PC ohne Autostart-Eintrag ab.

### Sicherheit
- Der Admin-Teil schreibt sein Ergebnis nur noch in eine neu angelegte Datei mit zufälligem Namen (vorher hätte ein untergeschobener Verweis eine fremde Datei mit Adminrechten überschreiben können).
- Selbst-Update: Die neue Version wird von der installierten, geschützten Kopie im Programmordner erneut geprüft, bevor sie installiert wird; die GitHub CLI läuft nie mit Adminrechten.
- Vorabversionen (z. B. `0.5.0-beta`) werden nicht als Update angeboten, wenn die fertige Version schon da ist.
- Nicht mehr gepflegte Bibliothek (`chrono`) entfernt – die Uhrzeit kommt jetzt direkt von Windows; eine vom Autor zurückgezogene Schrift-Bibliothek (`owned_ttf_parser`) aktualisiert. Die Abhängigkeiten werden bei jedem Push automatisch auf Sicherheitslücken geprüft.
