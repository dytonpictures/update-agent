# Änderungen

Jede Version hat hier einen Abschnitt `## <Version>`. Beim Release (Tag `vX.Y.Z`) übernimmt die Pipeline
genau diesen Abschnitt als Release-Notizen – der Agent zeigt ihn nach dem Update unter „Was ist neu?“.
Fehlt der Abschnitt, bricht das Release ab.

## 0.4.6

### Neu: Vorabversionen testen (Beta)
- Unter *Einstellungen → Allgemein → Update-Agent selbst* lässt sich **„Vorabversionen testen (Beta)“** einschalten. Dann bekommt dieser PC neue Versionen, bevor sie für alle freigegeben sind. Beim Umschalten fragt Windows nach Administratorrechten.
- Wenn in einer Vorabversion etwas nicht klappt, bitte über *Einstellungen → Info → Fehlerbericht erstellen* melden. Der Bericht nennt dann auch „Beta“.
- Neue Versionen erscheinen ab jetzt zuerst als Vorabversion und gehen erst nach dem Testen an alle PCs.

### Neu: Fehler melden
- **„Fehlerbericht erstellen“** unter *Einstellungen → Info*: Der Agent stellt einen Bericht zusammen (Version, Windows-Version, fehlgeschlagene Updates, letzte Log-Zeilen). Benutzername, PC-Name und Benutzerordner sind durch Platzhalter ersetzt. Du siehst den Text vorher und kannst ihn ändern; dann öffnet sich eine vorausgefüllte Meldung auf GitHub. Abgeschickt wird sie erst dort, von dir.
- **Fehler werden erkannt:** Nach einem Absturz, einer fehlgeschlagenen Suche oder fehlgeschlagenen Updates zeigt das Fenster „Es ist ein Fehler passiert“ mit „Fehler melden …“ und „Nicht melden“. Ohne Klick wird nichts gesendet.
- Jeder Bericht trägt eine **anonyme Kennung** (eine Zufallsnummer). Sie zeigt nur, welche Berichte vom selben PC kommen – nicht, wer du bist. Sie lässt sich zurücksetzen.

### Behoben
- **Optionale Windows-Updates** (Treiber, Vorschau-Updates) fehlten in der Liste, und als optional markierte Updates wurden ungefragt mitinstalliert. Jetzt stehen sie extra unter „Optionale Updates“, sind nicht vorausgewählt und werden nur installiert, wenn du sie anhakst. Automatische Updates installieren sie nie.
- **Häkchen wurden nicht beachtet:** „Alle Updates installieren“ im Infobereich hat abgewählte Programme und „Windows-Updates mitinstallieren“ wieder angehakt. Jetzt gilt, was du angehakt hast.
- **Hoher Stromverbrauch im Akkubetrieb:** Das Lade-Symbol hat das Fenster ununterbrochen neu gezeichnet, auch während einer langen Windows-Update-Suche. Jetzt nur noch 4-mal pro Sekunde. Die Suche im Hintergrund wartet im Akkubetrieb, bis das Netzteil wieder dran ist.
- **Das Fenster ging von selbst auf:** Nach der Installation und nach einem Update startet der Agent jetzt nur im Infobereich, eine Benachrichtigung sagt Bescheid. Das Fenster öffnet sich, wenn du den Agenten selbst startest oder auf das Symbol klickst.
- **Task-Manager und Explorer** zeigen jetzt „Update-Agent“ mit Herausgeber und Version statt nur `update-agent.exe`.

## 0.4.5

### Neu: Selbst-Update ohne GitHub CLI
- **Der Agent aktualisiert sich selbst**, ohne GitHub CLI und ohne Anmeldung. Jede neue Version ist digital signiert; der Agent prüft Signatur, Größe und Prüfsumme, bevor er etwas installiert, und nimmt nie eine ältere Version an.
- **Mit automatischen Updates** installiert der nächste Lauf die neue Agent-Version selbst, ohne Rückfrage. Abschaltbar unter *Einstellungen → Update-Agent selbst*. Das Fenster bzw. das Symbol im Infobereich startet sich danach von allein neu, sobald nichts mehr läuft.
- **Ohne automatische Updates** heißt es „Update-Agent X ist bereit“ mit „Jetzt installieren“.
- **Auch für Windows auf ARM** (z. B. Snapdragon-Laptops): Jedes Release enthält eine eigene ARM64-Version, das Selbst-Update wählt automatisch die passende.
- Für den Wechsel von 0.4.0 oder älter auf 0.4.5 einmal das bisherige Selbst-Update oder die Anleitung in der README nutzen; danach geht es von allein.

### Behoben
- **Lange Windows-Updates** galten nach 30 Minuten als „abgebrochen“, liefen aber weiter – die Oberfläche zeigte Falsches an, und die Sperre gegen gleichzeitige Installationen fiel weg. „Abgebrochen“ heißt jetzt nur noch: UAC-Abfrage abgelehnt.
- **Automatische Updates (geplanter Task):** Ein Fehler bei Windows Update verhinderte alle Programm-Updates. Jetzt wird er protokolliert, und die Programme werden trotzdem aktualisiert.
- **„Automatisch installieren“ einrichten, ändern oder entfernen** scheiterte ohne Adminrechte („als Administrator ausführen?“). Jetzt per UAC-Abfrage, und das Fenster bleibt dabei bedienbar.
- **Tray-Menü:** „Neu starten“ war während einer Installation anklickbar. Windows-Updates ließen sich ohne Adminrechte über „Alle Updates installieren“ nicht anstoßen, obwohl das per UAC-Abfrage geht.
- **Neuinstallation oder Deinstallation** konnte einen laufenden Update-Lauf (z. B. den geplanten Task) abbrechen. Jetzt wartet sie, bis er fertig ist.
- Scheiterte beim Aktualisieren das Kopieren der neuen Version, fehlte danach `update-agent.exe` – Startmenü, Autostart und Task zeigten ins Leere. Jetzt bleibt die alte Version erhalten.
- „Mit Windows starten“ aus einer heruntergeladenen Kopie trug diese Kopie ein statt der installierten Version.
- Schlug die Windows-Update-Suche fehl, blieb die Liste der vorigen Suche stehen (und wurde mitinstalliert). Eine bewusste Abwahl von „Windows-Updates mitinstallieren“ bleibt jetzt bei der nächsten Suche erhalten, solange keine neuen Updates dazukommen.
- Pfade mit Leerzeichen und `\` am Ende kommen beim Teil mit Adminrechten jetzt immer richtig an.
- Tooltip mit großer Lücke im Text.
- Uhrzeiten wie `+3:00` wurden beim Zeitplan angenommen.

### Automatische Updates (geplanter Task)
- **Läuft auch im Akkubetrieb** und wird beim Wechsel auf Akku nicht mehr abgebrochen; ein verpasster Termin (PC war aus) wird nachgeholt. Ein bestehender Task bekommt das, sobald man ihn einmal neu einrichtet (*Einstellungen → Automatisch installieren → Ändern*) oder den Agenten neu installiert.
- **Kein Konsolenfenster mehr** – wer es schloss, brach die Updates ab. Stattdessen kommt am Ende eine Benachrichtigung: „3 Updates installiert · 1 fehlgeschlagen · Bitte neu starten“. Kommandozeile: `update-agent update -y --quiet`.

### Besser
- **Spaltenköpfe in der Programmliste:** Über den Programmen stehen jetzt „Name“, „Quelle“ (winget, choco, office), „Version“, „Status“ und „Aktion“.
- **Lange Namen von Windows-Updates** werden umgebrochen statt rechts abgeschnitten; die KB-Nummer steht nicht mehr doppelt da.
- **Einfachere Sprache:** „1 Update“ / „3 Updates“ statt „Update(s)“, keine Fachwörter wie „Admin-Teil“, „Task“ oder „Prüfsumme“ mehr in Fenster und Meldungen. Während Windows nach Administratorrechten fragt, steht da: „Bitte bei der Windows-Abfrage auf „Ja“ klicken …“.
- **Fehlergründe auch für Windows Update:** statt nur „FEHLGESCHLAGEN“ z. B. „Zu wenig Speicherplatz auf dem Systemlaufwerk (0x80070070)“ oder „Der Windows-Update-Dienst ist deaktiviert“ – in Verlauf, Log und Konsole.

### Schneller
- Ob der Agent Adminrechte hat und ob Windows auf einen Neustart wartet, prüft er jetzt direkt bei Windows statt über eine PowerShell. Das Fenster öffnet spürbar schneller, und auf PCs mit gesperrter PowerShell (z. B. AppLocker) stimmt die Rechteprüfung.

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
