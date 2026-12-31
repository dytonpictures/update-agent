# Änderungen

Jede Version hat hier einen Abschnitt `## <Version>`. Beim Release (Tag `vX.Y.Z`) übernimmt die Pipeline
genau diesen Abschnitt als Release-Notizen – der Agent zeigt ihn nach dem Update unter „Was ist neu?“.
Fehlt der Abschnitt, bricht das Release ab.

Aufbau für Nutzer (einfache Sprache, ohne Emojis – die kann das Fenster unter „Was ist neu?“ nicht anzeigen):
`### Neu`, `### Verbessert`, `### Behoben`, `### Geplant (noch nicht in dieser Version)`. Jeder Punkt sagt,
was sich für dich ändert.

## 0.5.0

### Neu

- Unter Windows kannst du Fehlerberichte bei eingerichtetem Berichtsserver privat übermitteln. Wiederkehrende Fehler werden für GitHub zusammengefasst. Du prüfst den Text vor dem Versand.
- Das Dashboard zeigt offene Updates und deine Auswahl. In der Warteschlange kannst du sie vor der Installation prüfen. Unter „System“ findest du Diagnose und installierte Pakete, unter Windows steht die Programmliste unter „Programme“.
- Unter Windows kannst du Programme und Windows-Updates getrennt suchen. Über die Paket-ID kannst du auch eine ältere Version auswählen. Einzelne Versionen lassen sich unter „Ausschlüsse“ sperren.
- Windows zeigt den gespeicherten Zeitplan, letzte und nächste Ausführung und verpasste Termine. Du kannst mehrere Uhrzeiten eintragen und Bedingungen für Strom, Speicherplatz, Internetverbindung und Inaktivität festlegen.
- Auf Wunsch pausieren geplante Installationen bei erkannten Spielen oder Präsentationen und überspringen laufende Programme. Für reguläre Windows-Updates kannst du eine Wartezeit setzen. Erkannte Sicherheitsupdates bleiben sofort verfügbar.
- Im Verlauf kannst du nach Datum, Quelle und Meldung filtern und die Treffer als Text, CSV oder JSON exportieren.

### Verbessert

- Für die Hintergrundsuche kannst du zwei tägliche Zeitfenster festlegen. Das Suchintervall gilt für beide zusammen.
- Auf der Seite „Update-Agent“ kannst du den Agenten separat prüfen und frühere Änderungen nachlesen. Bei künftigen Selbst-Updates zeigt das Fenster den Downloadfortschritt. Bei einer Unterbrechung versucht der Agent, den Download fortzusetzen.
- Künftige Selbst-Updates prüfen, ob sich die neue Version starten lässt. Bei einem Fehler kann der Agent mit einer passenden Sicherung zur vorherigen Version zurückkehren. Unter Windows ist das auch von Hand möglich.
- Unter Windows kannst du für eine Installation aus der Warteschlange einen Neustart mit Vorwarnung erlauben. Die Einstellung gilt nur für diesen Auftrag.

## 0.4.12

### Neu

- Windows legt Einstellungen, Protokolle und den Fensterzustand im Installationsordner unter `Daten` für jedes Konto getrennt ab. Unter „Einstellungen → Info“ kannst du die Ordner öffnen.
- Der Update-Kanal steht unter Windows und Linux in `system.json`. Deine persönlichen Einstellungen und der letzte Suchzeitpunkt bleiben davon getrennt.

### Verbessert

- Der Agent übernimmt die bisherigen Einstellungen. Beim Update von 0.4.11 richtet er die neuen Windows-Ordner beim nächsten Start mit Administratorrechten ein. Bis dahin verwendet er die bisherigen Ordner.
- Eine beschädigte Systemkonfiguration gibt keine Vorabversionen frei. Beim Deinstallieren bleiben persönliche Daten standardmäßig erhalten.

## 0.4.11

### Neu

- Du kannst zwischen Stabil, Beta und Early Access wählen. Die Wahl gilt für den ganzen Rechner.
- Unter „Allgemein“ kannst du einstellen, wann und wie oft nach Updates gesucht wird und ob die Suche auch im Akkubetrieb läuft.
- Windows startet den installierten Agenten standardmäßig im Infobereich. Wenn du das Fenster gleich sehen möchtest, kannst du das separat einstellen.
- Auf schmalen Fenstern wandert die Navigation nach oben. Du siehst den Kanal und den Stand der letzten Suche in der Übersicht.

- Linux: Es gibt jetzt auch ein Paket für ARM-Rechner (`update-agent_0.4.11_arm64.deb`), zum Beispiel für
  einen Raspberry Pi mit 64-Bit-Ubuntu. Das Selbst-Update holt automatisch das Paket, das zum Rechner passt.
- Linux: Der Update-Agent aktualisiert sich jetzt selbst, wie unter Windows. Gibt es eine neue Version,
  steht im Fenster ein Hinweis mit dem Knopf „Jetzt aktualisieren“. Sind die automatischen Updates an,
  passiert das ohne Rückfrage. Installiert wird nur eine geprüfte, neuere Version. Wirksam ab dem
  nächsten Update nach 0.4.11.
- Linux: Unter „Allgemein“ gibt es jetzt wie unter Windows „Update-Agent automatisch aktualisieren“
  und die Auswahl des Update-Kanals. Beides gilt für alle Benutzer, darum fragt Ubuntu nach dem Passwort.

### Behoben

- Linux: Nach `update-agent update` in der Kommandozeile stimmt die Zahl der erfolgreichen und
  fehlgeschlagenen Updates jetzt. Vorher stand dort oft „0 erfolgreich“, obwohl alles geklappt hatte.
- Linux: Bekommt eine Snap-App einen neuen Stand mit gleicher Versionsnummer, siehst du jetzt den
  Unterschied (zum Beispiel „0.9 (Rev 391) → 0.9 (Rev 403)“) statt „0.9 → 0.9“.
- Linux: Lässt sich ein Paket nicht aktualisieren, werden die anderen trotzdem installiert. Vorher
  scheiterten alle zusammen.
- Linux: Installiert Ubuntu gerade selbst Updates im Hintergrund, wartet der Agent bis zu 10 Minuten,
  statt sofort mit einem Fehler aufzuhören.

## 0.4.8

### Neu
- **Update-Agent für Linux (Ubuntu):** Bei den Dateien dieser Version liegt jetzt ein Paket für Ubuntu (`update-agent_0.4.8_amd64.deb`). Es aktualisiert Programme aus apt, Snap und Flatpak, mit Fenster, Symbol im Infobereich und auf Wunsch automatisch nach Zeitplan. Das Linux-Paket ist neu und noch im Test – bitte melde, was nicht klappt. Neue Linux-Versionen installierst du vorerst von Hand.
- **Menü zum Einklappen:** Mit dem Knopf mit den drei Strichen oben links klappst du das Menü ein. So bleibt mehr Platz für die Liste der Updates. Das Fenster merkt sich deine Wahl.

### Verbessert
- **Nachvollziehbar, was drinsteckt:** Zu jeder Version gibt es jetzt eine Liste aller enthaltenen Bausteine mit Version (für Windows und für Linux). Damit lässt sich schnell prüfen, ob eine bekannte Sicherheitslücke betroffen ist.

### Geplant (noch nicht in dieser Version)
- Linux-Paket aktualisiert sich selbst, wie unter Windows.
- Weitere Sicherheitsprüfungen, zum Beispiel für den Chocolatey-Ordner.
- Gleiche Namen für alle Aktionen im Fenster, im Infobereich und in der Kommandozeile – als Grundlage für die Übersicht über mehrere PCs (Serverversion).
- Hinweis, wenn sich das Windows-Subsystem für Linux (WSL) nicht aktualisieren lässt, weil es gerade läuft.

## 0.4.7

Diese Version schließt Sicherheitslücken. Bitte installiere sie bald. Neue Funktionen gibt es keine.

### Behoben
- **Selbst-Update sicherer:** Ein schädliches Programm auf dem PC hätte die Abfrage nach Administratorrechten im Namen des Update-Agents auslösen und dabei eine fremde Datei als neue Version unterschieben können. Jetzt prüft der Update-Agent selbst, dass die neue Version von uns signiert und neuer als die installierte ist.
- **Automatische Updates sicherer:** Bei den automatischen Updates mit Administratorrechten startet der Update-Agent winget jetzt nur noch aus einem geschützten Windows-Ordner. Vorher hätte ein Programm ohne Administratorrechte winget austauschen können.
- **Keine fremden Dateien mehr verändern:** Mit Administratorrechten schreibt der Update-Agent sein Protokoll und seine Hinweise nur noch in seinen eigenen Ordner. Über eine umgelenkte Ordner-Verknüpfung ließ sich das vorher auf andere Dateien umbiegen.
- **Chocolatey sicherer:** Für Chocolatey-Updates nimmt der Update-Agent nur noch gültige Versionsnummern an.
- **Fehlerbericht:** Enthielt der Bericht bestimmte Sonderzeichen (zum Beispiel ein „İ“), wurden dein Name und dein Benutzerordner nicht entfernt. Das ist behoben. Außerdem wird jetzt auch der Name deines Netzwerks oder deiner Firma (Domäne) entfernt.

### Geplant (noch nicht in dieser Version)
- Weitere Sicherheitsprüfungen, zum Beispiel für den Chocolatey-Ordner.
- Menü links zum Einklappen, damit mehr Platz für die Update-Liste bleibt.
- Update-Agent für Linux (Ubuntu) mit Fenster und Symbol im Infobereich.

## 0.4.6

### Neu
- **Vorabversionen testen (Beta):** Wer neue Versionen vor allen anderen ausprobieren möchte, hakt unter *Einstellungen → Allgemein → Update-Agent selbst* „Vorabversionen testen (Beta)“ an. Windows fragt dabei nach Administratorrechten. Ohne Häkchen bekommst du wie bisher nur Versionen, die fertig getestet sind.
- **Fehler mit einem Klick melden:** Unter *Einstellungen → Info → Fehlerbericht erstellen* stellt der Agent alles zusammen, was beim Beheben hilft. Name, PC-Name und Benutzerordner werden vorher entfernt. Du siehst den Text, kannst ihn ändern und schickst ihn selbst auf GitHub ab – ohne deinen Klick wird nichts gesendet.
- **Hinweis bei Fehlern:** Geht etwas schief (Absturz, Suche oder Update fehlgeschlagen), zeigt das Fenster „Es ist ein Fehler passiert“ und bietet „Fehler melden …“ an.

### Verbessert
- **Akku hält länger:** Das Fenster verbraucht während einer Suche deutlich weniger Strom. Im Akkubetrieb sucht der Agent im Hintergrund nicht mehr, sondern wartet, bis das Netzteil wieder dran ist.
- **Optionale Windows-Updates** (Treiber, Vorschau-Updates) stehen jetzt in einer eigenen Liste. Sie sind nicht angehakt – du entscheidest selbst, ob sie installiert werden.
- **Ruhiger Start:** Nach der Installation und nach einem Update startet der Agent still im Infobereich und sagt per Benachrichtigung Bescheid, statt das Fenster zu öffnen.
- **Erkennbar im Task-Manager:** Dort und im Explorer steht jetzt „Update-Agent“ mit Version statt nur „update-agent.exe“.
- **Sicherer verteilen:** Neue Versionen gehen erst an alle, wenn sie als Vorabversion getestet wurden.

### Behoben
- Optionale Windows-Updates wurden teils ungefragt mitinstalliert.
- „Alle Updates installieren“ im Infobereich hat Programme wieder angehakt, die du abgewählt hattest.
- Das Fenster ging nach der Installation oder einem Update von selbst auf.

### Geplant (noch nicht in dieser Version)
- Menü links zum Einklappen, damit mehr Platz für die Update-Liste bleibt.
- Update-Agent für Linux (Ubuntu) mit Fenster und Symbol im Infobereich.
- Übersicht über mehrere PCs an einer Stelle (Serverversion).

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
