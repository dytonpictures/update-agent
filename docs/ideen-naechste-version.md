# Ideen für die nächste Version

Stand: 2026-12-17 · Grundlage: Code in `src/`, README, CLAUDE.md, Spec/Plan/Ledger der Verbesserungswelle 1.
Was im Ledger (`.superpowers/sdd/2026-12-16-verbesserungswelle/progress.md`) schon behoben ist, steht hier nicht.
Das neue Programmsymbol mit Desktop-Verknüpfung ist gerade in Arbeit und fehlt hier deshalb.
**In 0.4.5 behoben (zuerst als 0.4.1 geplant):** B1–B10, B12, B13, B14, S2, S6 und F1 (a) (Benachrichtigung nach dem Task-Lauf; siehe CHANGELOG). Noch offen aus Abschnitt 2: B11.
Zeilenangaben beziehen sich auf den Stand vom 17.12.2026. `cargo test`: 49/49 grün, ein Test aber einmal von vier Läufen rot (siehe D3).

---

## 1. Kurzfazit

1. **Lange Admin-Läufe werden nach 30 Minuten als „abgebrochen“ gewertet, laufen aber weiter** (B1). Große Windows-Updates dauern oft länger. Danach zeigt die Oberfläche etwas Falsches an, und die Sperre gegen gleichzeitige Installationen fällt weg.
2. **Der geplante Task ist der schwächste Teil.** Scheitert die Windows-Update-Suche, wird kein einziges Programm aktualisiert (B2). In der Oberfläche ohne Adminrechte lässt er sich gar nicht einrichten (B3). Er öffnet ein Konsolenfenster, dessen Schließen die Updates abbricht (B4). Im Akkubetrieb oder bei ausgeschaltetem PC zur geplanten Zeit fällt er still aus (B5).
3. **Was der Task getan hat, sieht der Nutzer nicht.** Es gibt keine Benachrichtigung und keinen Eintrag im Verlauf (F1).
4. **Kleine Bugs im Tray-Menü mit Folgen.** „Neu starten“ lässt sich während einer Installation anklicken (B6). Stehen nur Windows-Updates an, lassen sie sich ohne Adminrechte über das Tray-Menü nicht installieren, und der Hinweis dazu ist falsch (B7).
5. **Signierung und Fehlergründe für Windows Update.** Erst die Code-Signierung schützt Selbst-Updates wirklich (S3). Bei Windows Update fehlt der Fehlergrund, den es für winget und Chocolatey schon gibt (S6).

---

## 2. Bugs / Fixes (System)

### B1 – Admin-Teil gilt nach 30 Minuten als „abgebrochen“, läuft aber weiter (Bug)
- **Warum:** `installer::run_elevated_exe` wartet über `ps::run_timeout(…, 30 * sys::MINUTE)` auf `Start-Process -Wait` (`src/installer.rs:382-389`). Der Admin-Teil selbst darf deutlich länger laufen: Windows Update bis zu 4 Stunden (`src/winupdate.rs:12`), jedes Chocolatey-Paket bis zu 60 Minuten (`src/choco.rs:13`).
  **Fehlerszenario:** Ein kumulatives Update dauert 45 Minuten. Nach 30 Minuten wird die PowerShell-Hülle beendet. `run_elevated` meldet dann „Abgebrochen (keine Administratorrechte erteilt)“. Die Oberfläche behandelt das als abgebrochene UAC-Abfrage, setzt die Zeilen zurück und schreibt „übersprungen“ in den Verlauf (`src/gui.rs:749-761`). Anschließend gibt `install()` die `WorkLock` frei, während der Admin-Prozess weiter installiert. Ein zweiter Klick startet einen zweiten Admin-Lauf parallel. Den Bericht schreibt der erste Lauf später in eine Datei, die niemand mehr liest.
- **Vorschlag:** Den Admin-Prozess nicht über eine PowerShell mit Zeitlimit starten. Stattdessen `ShellExecuteExW` mit dem Verb `runas` und `SEE_MASK_NOCLOSEPROCESS` aufrufen und ohne eigenes Zeitlimit auf das Prozess-Handle warten. Das Limit übernehmen die Zeitlimits im Admin-Teil selbst. Einen abgebrochenen UAC-Dialog erkennt man an `ERROR_CANCELLED` (1223), und nur dieser Fall gilt als „abgebrochen“. Zusätzlich sollte `elevated::run` selbst eine eigene benannte Sperre halten. So weiß die Oberfläche, ob noch ein Admin-Lauf aktiv ist.
- **Nutzen:** Der Verlauf stimmt auch bei langen Windows-Updates, und es laufen nie zwei Admin-Läufe gleichzeitig.
- **Aufwand:** M · **Priorität:** hoch

### B2 – `update` (geplanter Task): Fehler bei Windows Update verhindert alle Programm-Updates (Bug)
- **Warum:** In `src/main.rs:486` bricht `winupdate::search()?` die ganze Funktion ab. Das passiert, *bevor* das erste Programm installiert wird (die Schleife beginnt erst in Zeile 521). Dasselbe gilt für `winupdate::install_all()?` in Zeile 541: Dann fehlen „Update beendet“ im Log und der Neustart-Hinweis, und `--reboot` greift nicht, obwohl Programme schon einen Neustart verlangt haben.
  **Fehlerszenario:** Der Windows-Update-Dienst ist deaktiviert, ein WSUS ist nicht erreichbar oder der Rechner ist kurz offline. Dann aktualisiert der nächtliche Task kein einziges Programm und endet mit Exit-Code 2.
- **Vorschlag:** Fehler bei Windows Update wie die Fehler einer Paketquelle behandeln: ins Log schreiben, `all_ok = false` setzen und weitermachen. Den Ablauf („was wird installiert, was übersprungen“) als reine Funktion herauslösen und testen, wie es CLAUDE.md für neue Logik verlangt.
- **Nutzen:** Ein Problem mit Windows Update blockiert nicht mehr die Programm-Updates.
- **Aufwand:** S · **Priorität:** hoch

### B3 – „Automatisch installieren“ lässt sich in der normalen Oberfläche nicht einrichten (Bug)
- **Warum:** Die Oberfläche läuft absichtlich ohne Adminrechte (CLAUDE.md, „Rechtetrennung“). „Einrichten“, „Ändern“ und „Entfernen“ rufen aber direkt `schedule::create` bzw. `schedule::remove` auf (`src/gui/pages.rs:761-784`). Das läuft über `schtasks /Create … /RL HIGHEST` (`src/schedule.rs:44-47`), und Windows verlangt dafür Adminrechte. Ergebnis: „schtasks ist fehlgeschlagen (als Administrator ausführen?)“. Den Task gezielt nachzurüsten geht nur über „Als Administrator neu starten“ oder die Neuinstallation. Außerdem läuft `schtasks` im Zeichendurchlauf, sodass das Fenster bis zu einer Minute (`sys::MINUTE`) einfrieren kann.
- **Vorschlag:** Den Befehl über die vorhandene UAC-Strecke laufen lassen: `run_elevated(["schedule", "--time", …, "--day", …])` bzw. `["schedule", "--remove"]`. Das CLI-Kommando gibt es schon (`src/main.rs:273-294`). Der Aufruf gehört in einen `start_job`, damit das Fenster bedienbar bleibt.
- **Nutzen:** Das Versprechen der Oberfläche („Einrichten“) gilt auch für Standardbenutzer.
- **Aufwand:** S · **Priorität:** hoch

### B4 – Geplanter Task öffnet ein Konsolenfenster; wer es schließt, bricht die Updates ab (Bug)
- **Warum:** Die EXE ist eine Konsolenanwendung (kein `#![windows_subsystem]`, grep ohne Treffer). Der Task läuft „nur wenn angemeldet“, also interaktiv (README, „Automatische Updates“), und startet `update-agent.exe update --yes` (`src/schedule.rs:43`). Windows öffnet dafür ein Konsolenfenster mit der winget- und Chocolatey-Ausgabe (`sys::status` mit sichtbarer Ausgabe, `src/winget.rs:96-99`). Wer das unbekannte Fenster schließt, beendet den Agenten mitten in der Installation. Beim Autostart (`gui --tray`) blitzt außerdem kurz ein Konsolenfenster auf, bis `detach_console` greift (`src/gui.rs:1295-1308`).
- **Vorschlag:** Einen eigenen Startmodus für den Task einführen, z. B. `update --yes --quiet`: ohne Konsolenausgabe und Pakete im stillen Modus (`quiet = true`), dazu `FreeConsole` gleich beim Start. Langfristig die EXE als GUI-Subsystem bauen und für CLI-Befehle `AttachConsole(ATTACH_PARENT_PROCESS)` nutzen. Damit verschwindet auch das Aufblitzen beim Autostart.
- **Nutzen:** Kein rätselhaftes Fenster in der Nacht, kein versehentlicher Abbruch.
- **Aufwand:** M · **Priorität:** hoch

### B5 – Geplanter Task fällt im Akkubetrieb oder bei ausgeschaltetem PC still aus (Bug, Windows-Standard nicht überschrieben)
- **Warum:** Der Task wird mit `schtasks /Create` ohne XML angelegt (`src/schedule.rs:44-51`). Damit gelten die Windows-Standards: Er startet nur am Netzteil (DisallowStartIfOnBatteries) und wird beim Wechsel auf Akku beendet (StopIfGoingOnBatteries), auch mitten in einer Installation. Er wird nicht nachgeholt, wenn der PC zur geplanten Zeit aus war (kein StartWhenAvailable). Das Standard-Zeitlimit liegt bei 72 Stunden. Der Hinweis in der Oberfläche („Installiert alle … Updates …, während du angemeldet bist“, `src/gui/pages.rs:787-791`) verspricht mehr.
- **Vorschlag:** Den Task über `schtasks /Create /XML <datei>` anlegen, mit `StartWhenAvailable=true`, `DisallowStartIfOnBatteries=false`, `StopIfGoingOnBatteries=false`, `ExecutionTimeLimit=PT6H` und `MultipleInstancesPolicy=IgnoreNew`. Die XML-Erzeugung ist eine reine Funktion und lässt sich testen. Optional „nur am Netzteil“ als Einstellung anbieten.
- **Nutzen:** Auf Laptops und abends ausgeschalteten PCs laufen die automatischen Updates wirklich.
- **Aufwand:** M · **Priorität:** hoch

### B6 – „Neu starten“ im Tray lässt sich während einer Installation anklicken (Bug)
- **Warum:** In `src/tray.rs:305` steht `self.reboot.set_enabled(reboot)`, ohne `idle`. Die Oberfläche sperrt denselben Knopf während einer Installation (`src/gui/pages.rs:399`). `Action::Reboot` plant ohne Rückfrage einen Neustart in 60 Sekunden (`src/tray.rs:206-212`).
  **Fehlerszenario:** Ein Neustart steht noch an, der Nutzer installiert gerade Windows-Updates und klickt im Tray auf „Neu starten“. Eine Minute später startet der Rechner mitten in der Installation neu.
- **Vorschlag:** `self.reboot.set_enabled(reboot && idle)`, dazu eine Rückfrage (siehe U1).
- **Nutzen:** Kein Neustart mitten in einer Installation.
- **Aufwand:** S · **Priorität:** hoch

### B7 – Tray: Windows-Updates ohne Adminrechte nicht installierbar, Hinweistext falsch (Bug)
- **Warum:** In `src/tray.rs:276` gilt `installable = installable_apps + if admin { n_win } else { 0 }`, und „Alle Updates installieren“ ist nur bei `installable > 0` aktiv (Zeile 302). Ohne Adminrechte zählen Windows-Updates also nie als installierbar, obwohl „Alle installieren“ sie über eine UAC-Abfrage mitinstalliert (`select_all(…, true)`, dann `run_elevated_part`, `src/gui.rs:889-893`).
  **Folgen:** (a) Stehen nur Windows-Updates an, ist der Eintrag ausgegraut. (b) Sonst steht dort „(3 von 5, Rest braucht Admin)“, installiert werden aber alle 5. Außerdem ist das dritte Tupel-Feld `allowed` immer `true` (Zeile 258), sodass der Zweig „(Admin nötig)“ (Zeilen 321-325) nie greift.
- **Vorschlag:** `installable = total`. Bei Bedarf stattdessen „(fragt nach Adminrechten)“ anzeigen. Den toten `allowed`-Zweig entfernen. Die Textlogik als reine Funktion testen, wie bei `agent_menu_text`.
- **Nutzen:** Das Tray-Menü macht, was es sagt.
- **Aufwand:** S · **Priorität:** mittel

### B8 – „Installierte Version ersetzen“ beendet einen laufenden geplanten Task (Bug)
- **Warum:** `install_from` ruft `stop_installed_instances` auf. Das beendet *jeden* Prozess aus dem Programmordner hart (`Stop-Process -Force`, `src/installer.rs:131-139, 157`). Das Selbst-Update hält dabei die `WorkLock` (Ledger, Fix #2), die anderen Wege aber nicht: „Ersetzen …“ aus einer heruntergeladenen Kopie (`src/gui/pages.rs:1022-1054`) und `install-self` in der Kommandozeile (`src/main.rs:607-643`).
  **Fehlerszenario:** Um 03:05 läuft der Task (`update --yes`) gerade bei Chocolatey, und jemand ersetzt die Version. Der Task wird mitten im Lauf beendet, ohne Ergebnis im Log.
- **Vorschlag:** In beiden Wegen vor dem Start des Admin-Teils `WorkLock::try_acquire()` holen und bis zum Ende halten. Ist die Sperre belegt, `BUSY_ELSEWHERE` melden. Dieses Muster gibt es schon in `self_update`.
- **Nutzen:** Eine Neuinstallation kann keinen Update-Lauf mehr zerschießen.
- **Aufwand:** S · **Priorität:** mittel

### B9 – Kein Rückweg, wenn das Kopieren der neuen EXE scheitert (Bug)
- **Warum:** In `src/installer.rs:159-165` wird erst `update-agent.exe` in `update-agent.old.exe` umbenannt und dann die neue Datei kopiert. Scheitert `fs::copy`, etwa weil der Virenscanner die Datei sperrt oder die Platte voll ist, bricht die Funktion mit `?` ab. `update-agent.exe` fehlt dann, und Startmenü, Autostart, geplanter Task und Apps & Features zeigen ins Leere. Nebenbei: Beim Selbst-Update läuft der Aufrufer weiter (`keep_pid`), daher scheitert `remove_file(old)` in Zeile 165, und `update-agent.old.exe` bleibt bis zur nächsten Installation liegen.
- **Vorschlag:** Wenn das Kopieren scheitert, `old` wieder in `dst` umbenennen und den Fehler melden. Beim Start der installierten Version eine übrig gebliebene `update-agent.old.exe` löschen, was nur mit Adminrechten geht, oder sie mit `MoveFileEx(…, MOVEFILE_DELAY_UNTIL_REBOOT)` zum Löschen vormerken.
- **Nutzen:** Ein fehlgeschlagenes Update hinterlässt keinen kaputten Agenten.
- **Aufwand:** S · **Priorität:** mittel

### B10 – „Mit Windows starten“ aus einer heruntergeladenen Kopie zeigt auf die Kopie (Bug)
- **Warum:** In der Oberfläche ruft der Schalter `autostart::set(...)` auf (`src/gui/pages.rs:589`), und das trägt `current_exe()` ein (`src/autostart.rs:22-24`). Läuft gerade eine Kopie aus „Downloads“, startet künftig diese alte Kopie mit Windows statt der installierten Version. Installer und Selbst-Update machen es richtig (`set_for(&sys::installed_exe(), …)`, `src/installer.rs:59`).
- **Vorschlag:** Ist der Agent installiert, immer `set_for(&sys::installed_exe(), …)` verwenden. Ist er nicht installiert, den Schalter mit dem Hinweis „erst installieren“ deaktivieren.
- **Nutzen:** Es startet immer die richtige, geschützte Version.
- **Aufwand:** S · **Priorität:** mittel

### B11 – Downgrade über die Kommandozeile wird nicht ausgeschlossen; der Task macht es nachts rückgängig (Bug)
- **Warum:** Nach einem Downgrade schließt die Oberfläche das Programm automatisch aus (`src/gui.rs:643-665`). `update-agent install … --version` gibt nur einen Tipp aus (`src/main.rs:251-252`). Beim nächsten `update --yes` (geplanter Task) wird das Programm wieder auf die neueste Version gebracht.
- **Vorschlag:** Dasselbe Verhalten wie in der Oberfläche: Ist die Zielversion älter als die installierte (`apps::arrow == "↓"`), das Programm in die Ausschlussliste aufnehmen und das ausgeben. Optional mit `--no-exclude` abschaltbar.
- **Nutzen:** Kommandozeile und Oberfläche verhalten sich gleich, ein Downgrade bleibt bestehen.
- **Aufwand:** S · **Priorität:** mittel

### B12 – Fehlgeschlagene Windows-Update-Suche lässt die alte Liste stehen (Bug)
- **Warum:** Im Fehlerfall schreibt `search()` nur ins Log, `g.win` bleibt unverändert (`src/gui.rs:485-492`). Angezeigt werden also Updates von der vorigen Suche, und sie bleiben zur Installation ausgewählt. Außerdem setzt jede erfolgreiche Suche `win_selected` wieder auf `true` (Zeile 488) und überschreibt damit eine bewusste Abwahl.
- **Vorschlag:** Bei einem Fehler `g.win.clear()` aufrufen und „Windows Update: Suche fehlgeschlagen“ im Bereich anzeigen. `win_selected` nur bei neu hinzugekommenen Updates zurücksetzen.
- **Nutzen:** Die Liste zeigt den tatsächlichen Stand.
- **Aufwand:** S · **Priorität:** niedrig

### B13 – Tooltip mit großem Leerzeichenblock (Bug, Text)
- **Warum:** In `src/gui.rs:1086` enthält das Zeichenkettenliteral „…nicht mehr␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣␣ automatisch ausgewählt…“. Vermutlich ist ein `\` für die Zeilenfortsetzung verloren gegangen. Der Tooltip zeigt die Lücke.
- **Vorschlag:** Den Text als eine Zeile schreiben oder `\` am Zeilenende setzen.
- **Nutzen:** Sauberer Hinweistext.
- **Aufwand:** S · **Priorität:** niedrig

### B14 – Doku widerspricht dem Code (Fix)
- **Warum:**
  - README Zeile 159 und CLAUDE.md Zeile 59 sagen „Absender erscheint als ‚Windows PowerShell‘“. `notify::toast` registriert aber eine eigene App-ID mit dem Namen „Update-Agent“ (`src/notify.rs:17-30`).
  - README Zeile 126 sagt „Eine Installation im eigentlichen Sinn gibt es nicht“, obwohl es `install-self` gibt.
  - Die Fenster-Skizze in README Zeilen 132-146 zeigt die alte Knopfleiste ohne Navigationsbaum.
  - README Zeile 187 spricht vom Abschnitt *Automatik*; der Schalter liegt heute unter *Allgemein → Start*.
  - Das Tray-Menü in README Zeilen 170-183 hat keinen Agent-Update-Eintrag.
- **Vorschlag:** README und CLAUDE.md angleichen, wie es CLAUDE.md für Funktionsänderungen ohnehin verlangt.
- **Nutzen:** Wer die Doku liest, findet, was beschrieben ist.
- **Aufwand:** S · **Priorität:** niedrig

---

## 3. Sicherheit & Robustheit

### S1 – Fremdes Admin-Konto bei der UAC-Abfrage: Task und Einstellungen landen beim falschen Konto
- **Warum:** Die Deinstallations-Befunde wurden über `--skip-user` behoben (Ledger, Zeile 61). Zwei Stellen fehlen dabei noch:
  - **Task:** `schtasks /Create` ohne `/RU` (`src/schedule.rs:44-47`) legt den Task für das Konto an, das die UAC-Abfrage bestätigt hat. Der Task läuft dann „nur wenn angemeldet“ als *dieses* Admin-Konto und damit bei einem Standardbenutzer praktisch nie. winget ist außerdem an das Benutzerkonto gebunden (README).
  - **Einstellungen:** Der Admin-Teil liest die Konfiguration aus `%APPDATA%` des Admin-Kontos (`src/elevated.rs:97`, `src/store.rs:9-14`). Ein vom Nutzer abgeschalteter Wiederherstellungspunkt (`disable_restore_point`) wird dann trotzdem angelegt.
- **Vorschlag:** Den Benutzernamen des Aufrufers (Prozess ohne Adminrechte) an den Admin-Teil übergeben und den Task mit `/RU <Benutzer> /IT` anlegen (im XML aus B5: `<Principal><UserId>`). Für den Wiederherstellungspunkt die Einstellung als Argument mitgeben, z. B. `--no-restore-point`, statt sie im Admin-Teil aus dem Profil zu lesen.
- **Nutzen:** Automatische Updates funktionieren auch bei Standardbenutzer plus Admin-Konto, dem empfohlenen Aufbau, und Einstellungen gelten verlässlich.
- **Aufwand:** M · **Priorität:** mittel

### S2 – Admin-Prüfung ohne PowerShell
- **Warum:** `ps::is_admin()` startet jedes Mal eine PowerShell (`src/ps.rs:48-55`). Aufgerufen wird es beim Start der Oberfläche im UI-Thread (`src/gui.rs:295`), vor jedem gh-Aufruf (`src/selfupdate.rs:148`), in `install_from`, `uninstall` und `elevated::run` (`src/installer.rs:148, 290`, `src/elevated.rs:91`). Ist PowerShell gesperrt (AppLocker, Constrained Language Mode) oder hängt sie, gibt die Funktion stillschweigend `false` zurück. Dann scheitert z. B. eine Installation mit Adminrechten mit „Installieren braucht Administratorrechte“.
- **Vorschlag:** Den Prozess-Token direkt prüfen: `OpenProcessToken` plus `GetTokenInformation(TokenElevation)`, oder `CheckTokenMembership` für die Administratorgruppe. Das ist reines Win32 wie in `sys.rs`.
- **Nutzen:** Das Fenster startet schneller, und die Rechteprüfung ist verlässlich, auch auf abgesicherten Firmen-PCs.
- **Aufwand:** S · **Priorität:** mittel

### S3 – Code-Signierung und Signaturprüfung beim Selbst-Update
- **Warum:** Die Prüfsumme stammt aus demselben Release und schützt nur vor beschädigten Downloads (`src/selfupdate.rs:6-8`, Spec „Grenzen“). Smart App Control blockiert die unsignierte EXE (README, „Smart App Control & Signierung“). In `.github/workflows/build.yml` ist der Platz für die Signierung vorgesehen, aber leer.
- **Vorschlag:** Im Build signieren (OV-Zertifikat oder Cloud-Signing). Zusätzlich in `install_verified` nach dem Hash-Abgleich die Authenticode-Signatur der bereitgestellten `update-agent.new.exe` prüfen (`WinVerifyTrust`, dazu Abgleich des Herausgebers mit dem eigenen Zertifikat). Ohne gültige Signatur nicht installieren.
- **Nutzen:** Läuft auf PCs mit Smart App Control. Ein manipuliertes Release würde auch bei kompromittiertem Repo nicht installiert.
- **Aufwand:** M (plus Zertifikatskosten) · **Priorität:** hoch

### S4 – Office-Update blockiert den Agenten bis zu 90 Minuten
- **Warum:** `office::update` stößt das Update mit `updatepromptuser=true` an und fragt dann alle 20 Sekunden bis zu 90 Minuten lang die Version ab (`src/office.rs:24-25, 132-179`). So lange sind `busy` und die `WorkLock` belegt. Ist Word geöffnet und klickt niemand auf die Office-Rückfrage, etwa nachts beim Task, wartet der Agent 90 Minuten und meldet dann einen Fehlschlag. Alle Updates danach warten so lange. Beenden über das Tray-Menü wird abgelehnt („Bitte warten“, `src/tray.rs:213-218`).
- **Vorschlag:** Office als „angestoßen“ führen. Nach dem erfolgreichen Start des Clients nur kurz warten, etwa 2 Minuten, und dann mit „Office aktualisiert sich im Hintergrund“ als Erfolg werten. Die nächste Suche bestätigt die Version. Office in der Reihenfolge immer zuletzt ausführen. Im unbeaufsichtigten Lauf (Task) `updatepromptuser=false` verwenden, dann verschiebt Office das Update selbst.
- **Nutzen:** Kein langes Hängen, andere Updates laufen weiter.
- **Aufwand:** M · **Priorität:** mittel

### S5 – Windows Update installiert vermutlich auch optionale Vorschau-Updates (Verdacht) – erledigt (#9)
- **Warum:** Die Suchkriterien lauten `IsInstalled=0 and IsHidden=0 and Type='Software'` (`src/winupdate.rs:7`), ohne `BrowseOnly=0`. Die Windows-Update-API liefert damit nach unserem Verständnis auch optionale Updates, die Windows selbst nur auf Wunsch installiert, z. B. Vorschau-Updates („Preview“). `install_all` installiert alles Gefundene (Zeilen 60-65). Nicht auf einem Testsystem nachgeprüft.
- **Vorschlag:** In der Suche die Eigenschaft `BrowseOnly` mit ausgeben und prüfen. Bestätigt sich der Verdacht, standardmäßig `BrowseOnly=0` setzen und optionale Updates über eine Einstellung („auch optionale Updates“) anbieten.
- **Nutzen:** Der Agent installiert nicht mehr als Windows selbst, also keine Vorschau-Updates ohne Zustimmung.
- **Aufwand:** S · **Priorität:** mittel

### S6 – Fehlergründe auch für Windows Update
- **Warum:** Für winget, Chocolatey und Office gibt es seit Welle 1 lesbare Gründe. Windows Update meldet nur `code` 2 bis 5 als „FEHLGESCHLAGEN“ (`src/winupdate.rs:72-75, 82-90`). Den Fehlercode (`GetUpdateResult(n).HResult`) und das Ergebnis von `$d.Download()` (Zeile 70, verworfen) gibt das Skript nicht aus. Bei Fehlschlägen steht im Verlauf nur „Windows [FEHLGESCHLAGEN] Titel“.
- **Vorschlag:** `hresult` je Update und das Download-Ergebnis mit ins JSON schreiben. Die häufigsten Codes kurz erklären, z. B. 0x80240022, 0x800F0922 und 0x80070070 (Speicherplatz), sonst „Windows-Update-Fehlercode 0x…“. Der Grund steht wie bei den anderen Quellen in Tooltip, Verlauf und Log.
- **Nutzen:** Der Nutzer weiß, ob Speicherplatz, Netz oder ein Neustart fehlt.
- **Aufwand:** S · **Priorität:** mittel

### S7 – Einzelinstanz sucht das Fenster nur über den Titel (Verdacht)
- **Warum:** `focus_existing_instance` holt das Fenster mit `FindWindowW(NULL, "Update-Agent")` nach vorn (`src/gui.rs:1272-1276`). Jedes andere Fenster mit genau diesem Titel passt auch, etwa ein Explorer-Fenster eines Ordners „Update-Agent“. Ein zweiter Start holt dann womöglich das falsche Fenster nach vorn, und der Agent bleibt im Tray versteckt.
- **Vorschlag:** Das Fenster-Handle beim Start in einem benannten Speicherbereich oder unter HKCU ablegen, oder `FindWindowW` mit der Fensterklasse von winit aufrufen und zusätzlich die Prozess-ID prüfen (`GetWindowThreadProcessId` gegen den Programmpfad).
- **Nutzen:** Ein zweiter Start öffnet verlässlich den Agenten.
- **Aufwand:** S · **Priorität:** niedrig

### S8 – Fehlende Adminrechte dürfen nicht umgangen werden (Vorgabe des Nutzers, 17.12.2026)
- **Grundsatz:** Wer keine Adminrechte erlangen kann – aus welchen Gründen auch immer –, darf über den Agenten auch keine Wirkung mit Adminrechten erreichen. Admin-Wirkung nur über die UAC-Abfrage (Admin-Kennwort) oder einen Task, den ein Admin eingerichtet hat und dessen Verhalten kein Standardbenutzer beeinflussen kann.
- **Heute erfüllt:** Chocolatey/Windows Update/Installieren/Deinstallieren/Selbst-Update nur per UAC; `elevated-install` nur für frisch als veraltet bestätigte Chocolatey-Pakete; `install-verified` nur aus der geschützten Kopie; gh nie erhöht; Report-Datei nicht umleitbar (`create_new`).
- **In 0.4.7 behoben (Sicherheitsprüfung 20.12.2026):** `install-verified` vertraut keiner Prüfsumme des Aufrufers mehr, sondern lädt das signierte Manifest selbst und nimmt nur neuere Versionen (`selfupdate::expected_entry`); winget mit Adminrechten nur aus `Program Files\WindowsApps` (Punkt 2); `elevated-install` prüft Paketversion (`is_safe_version`) und Ergebnisdatei (Name, keine Verknüpfung); Schreiben mit Adminrechten in Benutzerordner nur ohne Verknüpfung im Pfad (`sys::safe_to_write`); Fehlerbericht schwärzt auch bei Sonderzeichen und die Domäne.
- **Noch offen aus der Prüfung:** Chocolatey-Ordnerrechte (Punkt 4); `exe_is_protected` prüft nur den Pfadanfang (Task nur für `installed_exe()` erlauben); erhöhte Starts aus der GUI nehmen `current_exe()` statt der installierten Kopie; `WorkLock` im Namensraum `Local\`; Manifest ohne Ablaufdatum (Updates lassen sich aufhalten, nicht zurückdrehen); Linux: Timer und CLI nehmen keine `WORK_LOCK`, `runtime_dir` prüft den Besitzer nicht.
- **Zu prüfen / abzusichern:**
  1. *Geplanter Task (`/RL HIGHEST`):* Darf ein Standardbenutzer ihn per `schtasks /Run` auslösen oder seine Aktion ändern? Rechte des Tasks (Security Descriptor) prüfen und ggf. setzen; Test, der die Task-XML auf erwartete Rechte prüft.
  2. *winget im erhöhten Task:* winget liegt als App-Alias im Benutzerprofil (README „Bekannte Restrisiken“). Ein Programm, das als dieser Benutzer ohne Erhöhung läuft, könnte den Alias manipulieren → Weg an UAC vorbei. Optionen: winget im Task gar nicht erhöht ausführen (Programme im Benutzerkontext, nur Windows Update/Chocolatey erhöht) oder die Signatur der aufgelösten `winget.exe` (Microsoft) vor dem Start prüfen.
  3. *Konfiguration in `%APPDATA%`:* Alles, was ein erhöhter Prozess daraus liest, darf nur einschränken (Ausschlüsse, `disable_*`), nie Rechte, Programme, Pfade oder Quellen freigeben. Als Regel festhalten und bei neuen Einstellungen prüfen.
  4. *Chocolatey-Ordner:* Ist `C:\ProgramData\chocolatey` für Standardbenutzer beschreibbar (ältere Installationen), wäre `choco.exe` im Admin-Teil austauschbar. Vor erhöhtem Aufruf die Ordnerrechte prüfen und Chocolatey sonst verweigern (mit Hinweis).
  5. *Richtlinien respektieren:* Ist UAC per Richtlinie so eingestellt, dass Standardbenutzer gar nicht erhöhen dürfen („Anforderungen für erhöhte Rechte automatisch ablehnen“), keine Schaltflächen anbieten, die nur scheitern; klar sagen „Dafür braucht es einen Administrator“.
- **Nutzen:** Der Agent bleibt auch in verwalteten Umgebungen (Firma, Familie, Schule) vertrauenswürdig.
- **Aufwand:** M · **Priorität:** hoch

---

## 3b. Software-Aufbau (eigenes Projekt nach 0.4.5, Wunsch des Nutzers 17.12.2026)

Bestandsaufnahme (Stand 0.4.1): 7 850 Zeilen. Am größten sind `gui.rs` (1 400), `gui/pages.rs` (1 240) und `main.rs` (890).
PowerShell wird an 13 Stellen gestartet, `reg.exe` an mehreren. Win32-FFI ist verstreut (`sys.rs`, `gui::win`, `tray.rs`).

### A1 – Ablauf „Updates installieren“ an einer Stelle
- **Warum:** Die Reihenfolge (suchen, filtern, Wiederherstellungspunkt, Programme, Windows, Neustart, Benachrichtigung) gibt es zweimal: in `main.rs::update` (Kommandozeile/Task) und in `gui.rs::install` samt `run_elevated_part`. Fixes müssen doppelt gemacht werden (B2 betraf nur die eine Seite).
- **Vorschlag:** Modul `run.rs` mit einer reinen Planungsfunktion (`plan(&found, &cfg, admin) -> Plan`, testbar) und einem Ausführer mit Rückmelde-Callback, den Oberfläche, Tray und Task gemeinsam nutzen.
- **Aufwand:** M–L · **Priorität:** hoch

### A2 – Oberfläche aufteilen
- **Vorschlag:** `gui.rs` in `gui/state.rs` (Shared, RowState), `gui/jobs.rs` (start_job, search, install, Agent-Update), `gui/win.rs` (Fenster/Einzelinstanz) aufteilen. `pages.rs` je Seite in `gui/pages/*.rs`. Kein Verhaltenswechsel; die Tests ziehen mit um.
- **Aufwand:** M · **Priorität:** mittel

### A3 – Weniger PowerShell, mehr direkte Windows-Aufrufe
- **Vorschlag:** Ein Modul `win32.rs` bündelt die FFI. Registry über `RegGetValueW`/`RegSetValueExW` statt `reg.exe`; Verknüpfungen über `IShellLinkW`; Hash über `sha2` (kommt mit 0.4.5). Windows Update und Benachrichtigungen bleiben vorerst in PowerShell (COM/WinRT ohne große Abhängigkeit wäre viel Code).
- **Nutzen:** schneller, läuft auch bei gesperrter PowerShell (AppLocker), weniger Angriffsfläche.
- **Aufwand:** M · **Priorität:** mittel

### A4 – Admin-Teil als klar abgegrenzte Schnittstelle
- **Vorschlag:** Alle erhöhten Befehle (`elevated-install`, `install-verified`, `schedule`, `install-self --skip-user`, `uninstall --skip-user`) bekommen einen gemeinsamen Eintrittspunkt, der Herkunft und Argumente prüft (S8). Dazu ein Test je Befehl, der zeigt, dass Benutzer-Config nur einschränkt.
- **Aufwand:** M · **Priorität:** mittel

---

## 4. Neue Funktionen

### F1 – Ergebnis des automatischen Laufs sichtbar machen
- **Warum:** `update` (geplanter Task) schreibt nur ins Log und auf die Konsole (`src/main.rs:424-576`) und schickt keine Benachrichtigung. Der Verlauf der Oberfläche enthält nur die aktuelle Sitzung (`Shared.log`, `src/gui.rs:73, 102-112`). Morgens sieht der Nutzer also nicht, was nachts installiert wurde, was fehlgeschlagen ist und ob ein Neustart nötig ist. Das erfährt er nur über „Logdatei öffnen“.
- **Vorschlag:** (a) Am Ende von `update` eine Benachrichtigung schicken, „5 Updates installiert, 1 fehlgeschlagen · Neustart nötig“, sofern Benachrichtigungen an sind. Der Task läuft in der Benutzersitzung, `notify::toast` funktioniert also. (b) Eine kleine Zusammenfassung des letzten Laufs speichern (`last-run.json` in `%LOCALAPPDATA%`, atomar wie `failures.json`). Die Übersicht zeigt dann „Letzter automatischer Lauf: heute 03:00 – 5 OK, 1 Fehler [Details]“. Die Fehlschläge fließen in `failure_counts` ein.
- **Nutzen:** Die Automatik wird nachvollziehbar, Fehlschläge fallen auf.
- **Aufwand:** M · **Priorität:** hoch

### F2 – Laufende Installation abbrechen („nach dem aktuellen Paket stoppen“)
- **Warum:** `start_job` hat keinen Abbruchweg (`src/gui.rs:383-410`), und „Beenden“ im Tray wird während einer Aufgabe abgelehnt (`src/tray.rs:213-218`). Bei 15 ausgewählten Paketen, Office (S4) oder Windows Update (bis zu 4 Stunden) bleibt nur der Task-Manager.
- **Vorschlag:** Ein `AtomicBool` „Abbruch gewünscht“ in `Shared`. `run_items` prüft es vor jedem Paket, das laufende Paket wird nicht hart beendet. Den Knopf „Nach diesem Paket stoppen“ neben dem Fortschrittsbalken und im Tray-Menü anbieten. Nicht gestartete Zeilen gehen zurück auf `Idle`.
- **Nutzen:** Kontrolle über lange Läufe, ohne Installer hart abzuwürgen.
- **Aufwand:** M · **Priorität:** mittel

### F3 – „Diese Version überspringen“ statt dauerhaft ausschließen
- **Warum:** Es gibt nur den dauerhaften Ausschluss (`Config.exclude`, `src/store.rs:27-28`). Selbst der Tipp nach wiederholten Fehlschlägen empfiehlt den dauerhaften Ausschluss (`src/gui.rs:636-641`). Ein ausgeschlossenes Programm bekommt dann auch künftige Sicherheitsupdates nicht mehr.
- **Vorschlag:** Neues Feld `skip_versions: {id: version}` in der Konfiguration (`#[serde(default)]`, abwärtskompatibel). Im „…“-Menü einen Eintrag „Version X überspringen“ anbieten. Erscheint eine neuere Version, gilt der Eintrag automatisch nicht mehr. Die CLI bekommt `exclude add --version`.
- **Nutzen:** Eine kaputte Version lässt sich auslassen, ohne Sicherheitsupdates dauerhaft zu verlieren.
- **Aufwand:** M · **Priorität:** mittel

### F4 – Windows-Updates einzeln wählen und Fortschritt sehen
- **Warum:** Die Oberfläche kennt für Windows Update nur „alle oder keine“ (`src/gui/pages.rs:557-570`). `install_all` sucht neu und installiert alles, was es dabei findet. Das ist nicht unbedingt die angezeigte Liste (`src/winupdate.rs:54-65`). Fortschritt gibt es nur als „kann lange dauern“.
- **Vorschlag:** Bei der Suche die `UpdateID` mitliefern. In der Liste Häkchen je Update anbieten und `--windows-id <id>` an `elevated-install` übergeben. Der Admin-Teil installiert nur bestätigte IDs, nach dem Muster der Chocolatey-Gegenprüfung. Fortschritt: Updates einzeln herunterladen und installieren und den Stand zeilenweise in eine Fortschrittsdatei schreiben, die die Oberfläche liest.
- **Nutzen:** Problematische Updates lassen sich zurückstellen, und der Stand bei langen Läufen ist sichtbar.
- **Aufwand:** L · **Priorität:** mittel

### F5 – Erste Suche nach dem Autostart verzögern und nach dem Aufwachen nachholen
- **Warum:** Beim Start wird sofort gesucht (`src/gui.rs:348`), auch beim Autostart mit `gui --tray` direkt nach der Anmeldung. Dann laufen winget, Chocolatey, die Windows-Update-Suche und eine PowerShell für den Office-Feed parallel zum Anmeldevorgang. Ist das Netz noch nicht bereit, landen Fehler im Verlauf. Der 6-Stunden-Takt ist ein `thread::sleep` ab Programmstart (Zeilen 351-355). **Verdacht:** Bei Laptops, die oft im Standby sind, wird der Takt dadurch deutlich gestreckt, und eine verpasste Suche wird nicht nachgeholt.
- **Vorschlag:** Im Tray-Modus erst nach etwa 3 Minuten suchen. Den Takt über Uhrzeitvergleich steuern: jede Minute prüfen, ob die letzte Suche (`last_search` als Zeitstempel) mehr als 6 Stunden her ist.
- **Nutzen:** Schnellere Anmeldung, weniger Fehlmeldungen, verlässliche Hintergrundsuche.
- **Aufwand:** S · **Priorität:** niedrig

### F6 – Programm-Updates parallel herunterladen, dann nacheinander installieren (Idee des Nutzers)
- **Warum:** Heute läuft pro Paket „laden → installieren“ strikt nacheinander (`winget upgrade` je Paket, `src/winget.rs`). Bei mehreren großen Paketen (z. B. Git und Teams) wartet man auf jeden Download einzeln. Geprüft am 17.12.2026 (winget 1.30): `winget download --id … -d <ordner>` kann Installer vorab laden – auch mehrere gleichzeitig. `winget install` kann aber keine vorab geladene Datei verwenden, nur ein Manifest, das wieder auf die Download-Adresse zeigt (Folge: zweiter Download). Gleichzeitig *installieren* geht nicht (eine MSI-Installation zur Zeit; winget-Fehler 0x8A150102).
- **Vorschlag:** Zuerst ein Messversuch: Pakete per `winget download` vorab laden, dann `winget upgrade` starten und prüfen (Netzwerk-/Dateizugriffe, Zeit), ob winget die vorhandene Datei wiederverwendet. Nur wenn ja: Downloads parallel (begrenzt, z. B. 3), Installation weiter nacheinander. Wenn nein: Überlappung „Paket 2 lädt, während Paket 1 installiert“ verlangt eigenes Ausführen der Installer mit den stillen Parametern aus dem Manifest – fehleranfällig und an winget vorbei; dann lieber nicht.
- **Nutzen:** Deutlich kürzere Gesamtdauer bei vielen bzw. großen Updates.
- **Aufwand:** S (Messversuch) bzw. L (Umsetzung) · **Priorität:** mittel

---

## 5. Bedienung / UX (GUI, Tray, Texte)

### U1 – Neustart nur mit Rückfrage und mit Möglichkeit zum Abbrechen
- **Warum:** „In 1 Minute neu starten“ (Oberfläche, `src/gui/pages.rs:396-401, 1012-1018`) und „Neu starten“ im Tray (`src/tray.rs:206-212`) planen ohne Rückfrage einen Neustart in 60 Sekunden. Abbrechen geht nur über den Hinweis „shutdown /a“ im Verlauf. Ein Fehlklick kostet ungespeicherte Arbeit.
- **Vorschlag:** In der Oberfläche einen Bestätigungsdialog zeigen („Ungespeicherte Arbeit geht verloren“) mit Wahl zwischen jetzt, in 5 und in 30 Minuten. Nach dem Planen einen Banner mit „Neustart abbrechen“ anzeigen (`shutdown /a` über `sys::system_tool`). Im Tray den Eintrag erst nach Bestätigung im Fenster ausführen, oder einen Eintrag „Neustart abbrechen“ anbieten, solange einer geplant ist.
- **Nutzen:** Kein versehentlicher Neustart.
- **Aufwand:** S · **Priorität:** mittel

### U2 – Barrierefreiheit: Bedienelemente beschriften, Fehler nicht nur als Tooltip
- **Warum:** Der Bildschirmleser bekommt seine Informationen über AccessKit, das eframe in den Standard-Features mitbringt (`Cargo.lock`). Drei Stellen sind dafür ungünstig:
  - Das Auswahlkästchen jeder Zeile ist `Checkbox::without_text` (`src/gui.rs:1016`). Ein Bildschirmleser sagt nur „Kontrollkästchen“, ohne Programmnamen.
  - Das Zeilenmenü heißt „…“ (Zeile 1100).
  - Der Fehlergrund steht nur im Tooltip (Zeilen 1075-1078). Mit Tastatur oder Bildschirmleser kommt man praktisch nicht heran.
- **Vorschlag:** Die Kästchen mit dem Programmnamen beschriften, sichtbar oder per Bedienungshilfe-Label (`widget_info`/`labelled_by`). Den „…“-Knopf als „Aktionen für <Name>“ beschriften. Den Fehlergrund in einer aufklappbaren Zeile unter dem Eintrag zeigen, Tooltip zusätzlich. Dazu Tastenkürzel, z. B. Strg+A für alle auswählen und Strg+Enter für Installieren.
- **Nutzen:** Mit Tastatur und Bildschirmleser bedienbar, Fehlergründe für alle sichtbar.
- **Aufwand:** S · **Priorität:** mittel

### U3 – Seite „Automatisch installieren“ zeigt den echten Stand
- **Warum:** Die Seite zeigt immer „Täglich um 03:00“ (`sched_time: "03:00"`, `sched_day: None`, `src/gui.rs:296-297`), auch wenn ein Task für sonntags 12:30 eingerichtet ist. Ein Klick auf „Ändern“ setzt ihn unbemerkt auf täglich 03:00 zurück. Wann der Task zuletzt lief und mit welchem Ergebnis, steht nirgends, obwohl `schedule::show()` diese Angaben liefert (`src/schedule.rs:64-66`).
- **Vorschlag:** Beim Öffnen der Seite die Einstellungen des Tasks im Hintergrund auslesen, am robustesten über `schtasks /Query /XML`, und die Felder damit füllen. Dazu „Letzte Ausführung“ und „Nächste Ausführung“ anzeigen. Das Parsen als reine Funktion testen.
- **Nutzen:** Kein versehentliches Überschreiben, und man sieht, ob die Automatik läuft.
- **Aufwand:** S · **Priorität:** mittel

### U4 – „Zuletzt gesucht“ mit Datum
- **Warum:** Gespeichert wird nur `%H:%M` (`src/gui.rs:496`). Läuft der Agent tagelang im Tray, ist „zuletzt gesucht 14:02“ mehrdeutig: heute oder vor drei Tagen?
- **Vorschlag:** Den Zeitstempel speichern und anzeigen als „heute 14:02“, „gestern 14:02“ bzw. „12.12. 14:02“.
- **Nutzen:** Man sieht sofort, ob die Hintergrundsuche läuft.
- **Aufwand:** S · **Priorität:** niedrig

### U5 – Fehler im Verlauf zuverlässig markieren
- **Warum:** Rot markiert wird nur, wenn die Zeile „FEHLER“ oder „Fehler“ enthält (`src/gui/pages.rs:1145`). Nicht markiert werden u. a. „Agent-Update fehlgeschlagen: …“ (`src/gui.rs:563`), „Installation fehlgeschlagen (Code …)“ (`src/gui/pages.rs:1049`), „Deinstallation unvollständig – …“ (Zeile 1093) und „Wiederherstellungspunkt nicht möglich …“. Außerdem ist die Farbe das einzige Merkmal.
- **Vorschlag:** `Shared::log` bekommt eine Stufe (Info, Warnung, Fehler) statt einer Textsuche. Fehlerzeilen bekommen zusätzlich ein Zeichen (✗) für Farbenblinde, Warnungen ⚠. Im Verlauf ein Filter „nur Fehler“.
- **Nutzen:** Probleme fallen auf, auch ohne Farbsehen.
- **Aufwand:** S · **Priorität:** niedrig

---

## 6. Entwicklung & Betrieb (CI, Release, Tests, Verteilung)

### D1 – Release nur, wenn CI grün ist; Rechte in der Pipeline eng fassen
- **Warum:** `build.yml` erstellt bei einem Tag ein Release nach `cargo test --release`, ohne Format-, Clippy- und `cargo deny`-Prüfung. Die laufen nur in `ci.yml`, getrennt und ohne Abhängigkeit. Ein Tag auf einem roten Stand wird trotzdem veröffentlicht und dann per Selbst-Update an alle PCs verteilt. Außerdem gilt `permissions: contents: write` für *jeden* Push auf `main`, gebraucht wird es nur beim Release. Die Actions sind über Tags (`@v4`, `@v2`, `@stable`) statt über Commit-SHAs eingebunden.
- **Vorschlag:** `ci.yml` als `workflow_call` einbinden und den Release-Job mit `needs:` dahinter hängen. `contents: write` nur für den Release-Job vergeben. Die Actions auf SHAs festlegen; Dependabot für `github-actions` hält sie aktuell.
- **Nutzen:** Über das Selbst-Update gelangt nur geprüfter Code auf die PCs.
- **Aufwand:** S · **Priorität:** mittel

### D2 – Echte Release-Notizen für „Was ist neu“ — ✅ erledigt (0.4.0: Notizen aus `CHANGELOG.md`, Pipeline bricht ohne Abschnitt ab)
- **Warum:** Die Notizen kommen aus `gh release create … --generate-notes` (`build.yml`, letzte Zeile). Das listet Pull Requests auf. Ohne PR-Workflow (direkte Pushes) bleibt kaum mehr als „Full Changelog: …“. Genau diesen Text zeigt der Agent nach einem Update unter „Was ist neu“ (`src/selfupdate.rs:123-136`, `src/gui/pages.rs:982-991`).
- **Vorschlag:** Eine `CHANGELOG.md` mit Abschnitten je Version führen. In der Pipeline den Abschnitt zur Tag-Version herauslösen und mit `--notes-file` übergeben. Fehlt der Abschnitt, bricht die Pipeline ab, analog zur Prüfung von Tag und Cargo-Version.
- **Nutzen:** „Was ist neu“ sagt dem Nutzer tatsächlich etwas.
- **Aufwand:** S · **Priorität:** mittel

### D3 – Unzuverlässiger Test `agent_update_waits_for_running_installation` — ✅ erledigt (17.12.2026: Tests nutzen unter `cfg(test)` eine eigene Sperre `Local\UpdateAgentWorkTest-<pid>`)
- **Warum:** Beobachtet: Von vier Läufen von `cargo test` am 17.12.2026 schlug der erste in genau diesem Test fehl, drei Wiederholungen waren grün. Der Test nutzt die echte, rechnerweite Sperre `Local\UpdateAgentWork` (`src/sys.rs:259`, `src/gui.rs:1369-1393`). Auf dem Entwickler-PC läuft gleichzeitig der installierte Agent (`update-agent.exe`, Sitzung „Console“). Hält dieser oder ein zweiter Testlauf die Sperre, scheitert `expect("Sperre im Test frei")`. Auch ein Test des Selbst-Updates würde dann die echte Installation blockieren.
- **Vorschlag:** Den Namen der Sperre unter `cfg(test)` eindeutig machen (`Local\UpdateAgentWork-test-<pid>`), z. B. über eine Funktion `sys::work_lock_name()`.
- **Nutzen:** Die Testsuite ist reproduzierbar grün, und Tests stören den laufenden Agenten nicht.
- **Aufwand:** S · **Priorität:** mittel

### D4 – Abhängigkeiten nachziehen (für 0.4.6 vorgemerkt, 17.12.2026)
- **Warum:** Dependabot-PR #4 (tray-icon 0.21 → 0.28, base64 0.22 → 0.23) wurde geschlossen, damit 0.4.5 beim erprobten Stand bleibt. PR #3 (eframe 0.31 → 0.38) ebenfalls; der gehört zum Projekt „Software-Aufbau“ (3b).
- **Vorschlag 0.4.6:** tray-icon und base64 anheben. Einzige Code-Änderung laut Probe-Build: `MenuEvent::set_event_handler(Some(Arc::new(|e| …)))` in `tray.rs` (der Handler wird jetzt als `Arc` übergeben). Danach das Tray-Menü unter Windows ausprobieren: alle Einträge, „Einzeln aktualisieren“, Beenden, Neustart nach Agent-Update – wegen der bekannten Falle, dass das Menü im Handler nicht verändert werden darf.
- **Nutzen:** Aktuelle Bibliotheken, Dependabot schlägt sie sonst immer wieder vor.
- **Aufwand:** S · **Priorität:** mittel

---

## Übersicht

| # | Titel | Priorität | Aufwand |
|---|---|---|---|
| B1 | Admin-Teil gilt nach 30 Minuten als „abgebrochen“, läuft aber weiter | hoch | M |
| B2 | Fehler bei Windows Update verhindert alle Programm-Updates (`update`/Task) | hoch | S |
| B3 | Zeitplan in der normalen Oberfläche nicht einrichtbar | hoch | S |
| B4 | Task öffnet Konsolenfenster; Schließen bricht Updates ab | hoch | M |
| B5 | Task fällt im Akkubetrieb oder bei ausgeschaltetem PC still aus | hoch | M |
| B6 | „Neu starten“ im Tray während einer Installation klickbar | hoch | S |
| B7 | Tray: Windows-Updates ohne Admin nicht installierbar, Text falsch | mittel | S |
| B8 | „Ersetzen“/`install-self` ohne WorkLock beendet laufenden Task | mittel | S |
| B9 | Kein Rückweg, wenn das Kopieren der neuen EXE scheitert | mittel | S |
| B10 | Autostart aus Kopie zeigt auf die Kopie | mittel | S |
| B11 | CLI-Downgrade wird nicht ausgeschlossen | mittel | S |
| B12 | Fehlgeschlagene WU-Suche lässt alte Liste stehen | niedrig | S |
| B13 | Tooltip mit Leerzeichenblock | niedrig | S |
| B14 | Doku widerspricht dem Code | niedrig | S |
| S1 | Fremdes Admin-Konto: Task und Einstellungen beim falschen Konto | mittel | M |
| S2 | Admin-Prüfung ohne PowerShell | mittel | S |
| S3 | Code-Signierung und Signaturprüfung beim Selbst-Update | hoch | M |
| S4 | Office-Update blockiert bis zu 90 Minuten | mittel | M |
| S5 | WU installiert vermutlich optionale Vorschau-Updates (Verdacht) | mittel | S |
| S6 | Fehlergründe auch für Windows Update | mittel | S |
| S7 | Einzelinstanz sucht Fenster nur über den Titel (Verdacht) | niedrig | S |
| S8 | Fehlende Adminrechte dürfen nicht umgangen werden (Task, winget-Alias, Config, Chocolatey-Ordner, UAC-Richtlinie) | hoch | M |
| F1 | Ergebnis des automatischen Laufs sichtbar machen | hoch | M |
| F2 | Laufende Installation abbrechen | mittel | M |
| F3 | „Diese Version überspringen“ | mittel | M |
| F4 | Windows-Updates einzeln wählen und Fortschritt sehen | mittel | L |
| F5 | Erste Suche verzögern, nach dem Aufwachen nachholen | niedrig | S |
| F6 | Parallel herunterladen, nacheinander installieren (erst Messversuch) | mittel | S/L |
| U1 | Neustart mit Rückfrage und Abbrechen | mittel | S |
| U2 | Barrierefreiheit: Beschriftungen, Fehler nicht nur als Tooltip | mittel | S |
| U3 | Zeitplan-Seite zeigt den echten Stand | mittel | S |
| U4 | „Zuletzt gesucht“ mit Datum | niedrig | S |
| U5 | Fehler im Verlauf zuverlässig markieren | niedrig | S |
| D1 | Release nur bei grüner CI, Rechte eng fassen | mittel | S |
| D2 | ~~Echte Release-Notizen für „Was ist neu“~~ – erledigt | – | – |
| D3 | ~~Unzuverlässiger Test (globale Sperre)~~ – erledigt | – | – |

---

## Ideen von Marc (Dezember 2026, aus Kommentaren im Code)

Ohne Ticket, noch nicht bewertet. Was schon ein Ticket hat, steht unten dabei.

- **Tray-Symbol mit kleiner Animation, solange sich der Agent selbst aktualisiert.** Das Symbol (`kern/icon.rs`) wird zur Laufzeit gezeichnet; für eine Animation bräuchte es mehrere Bilder oder einen Takt im Tray. Offen: wie lange läuft ein Selbst-Update, und lohnt sich der Aufwand?
- **Programme, die ihre Updates von GitHub holen** und nicht in winget, Chocolatey, apt, Snap oder Flatpak stehen. Zu prüfen: Gibt es eine verlässliche Quelle (zum Beispiel GitHub-Releases mit Prüfsumme oder Signatur), und wie wird sie als zusätzliche `Quelle` im Kern eingebunden (`kern::quelle`)? Sicherheitsfrage vorweg: Eine solche Quelle darf nie etwas aus Benutzerordnern freigeben (CLAUDE.md, Sicherheits-Invarianten).
- **Sicherung im Installationsordner**, damit man bei einem fehlerhaften Agent-Update immer einen Rückweg hat: Ticket 17 (Sicherung und `rollback`) und 18 (automatisch).
- **Ausschlussliste:** saubere Liste, Mehrfachauswahl, „Rückgängig“: Ticket 19. Die Logik dafür steht schon im Kern (`kern::ausschluss::Ausschlussliste`).
- **Update-Kanäle als Auswahl in der Oberfläche**, falls weitere Kanäle dazukommen: Ticket 20. Die Liste der Kanäle steht schon im Kern (`kern::kanal::Kanal::alle`).
