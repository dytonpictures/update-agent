# Entwurf: gemeinsamer Kern für Windows und Linux, bessere Workflows

Stand: 2026-12-21 · Begriffe: `GLOSSARY.md` · Status: freigegeben am 2026-12-21

## Absicht

Windows und Linux haben eigene Typen und eigene Abläufe für dasselbe. Der Ablauf „suchen und installieren“ steht mehrfach da (Kommandozeile und Fenster je System) und ist nicht getestet, weil er fest an die externen Werkzeuge gebunden ist. Ziel ist ein Kern, den beide Systeme nutzen und der sich mit einer Testquelle prüfen lässt.

## Ziele und Nicht-Ziele

- **Am Verhalten ändert sich nichts.** Interne Befehle (`elevated-install`, `elevated-update`, `install-verified`), Bericht-Formate, `config.json`, Manifeste, Exit-Codes und Log-Zeilen bleiben, weil installierte Versionen sie verwenden.
- Die Fenster bleiben getrennt.
- Kein macOS, keine Serverversion, keine neuen Funktionen.
- Fehlschlag wäre: Der Rechteteil darf danach irgendetwas mehr als heute.

## Ansätze

| Ansatz | Abwägung |
|---|---|
| Alles in einem PR umschreiben | schnell am Stück, aber unter Windows nicht prüfbar, bevor alles fertig ist |
| **Schrittweise in kleinen PRs (gewählt von mir)** | länger Übergangszustände, dafür jeder Schritt testbar und rücknehmbar |
| Kern als eigenes Crate | erzwingt die Trennung, bringt aber Workspace und Build-Umbau mit; später möglich |

Für die Schnittstelle der Quellen: ein `trait Quelle` mit Adaptern. Ein `enum` mit Verzweigungen wäre kürzer, ließe aber keine Testquelle zu.

## Aufbau

```
src/
  main.rs     wählt nur die Plattform
  kern/       update, quelle, ablauf, ausschluss, rechteteil; dazu version, text, icon, ota
  win/        cli, quellen/, system/, agent/, daten/, fenster/
  linux/      cli, quellen/, system/, agent/, fenster/
```

`win/` statt `windows/`, damit der Name nicht mit Windows-Bibliotheken verwechselt wird.

## Schnittstellen

```rust
trait Quelle: Send + Sync {
    fn name(&self) -> QuellenName;
    fn braucht_rechte(&self) -> bool;
    fn suchen(&self) -> Result<Vec<Update>>;
    fn installieren(&self, updates: &[Update], melden: &dyn Fn(Ereignis)) -> Vec<(Schluessel, Ergebnis)>;
}

// kern::ablauf
fn suchen(quellen: &[Box<dyn Quelle>], ausschluesse: &Ausschluesse) -> Fund;
fn installieren(quellen: &[Box<dyn Quelle>], auswahl: &Auswahl, rechte: &dyn Rechte, melden: &dyn Fn(Ereignis)) -> Bericht;
```

- `Schluessel` ist Quelle plus Kennung. Ausschlüsse wirken weiter nur über die Kennung.
- `Rechte` hat die Adapter UAC mit Ergebnisdatei, `pkexec` mit Ergebniszeile, „schon Admin/root“ und einen für Tests.
- Besonderheiten bleiben bei ihrem System: Dubletten winget/Chocolatey und Office ersetzt winget (Abgleich nach der Suche, als Funktion übergeben), Versionswahl und Downgrade (eigener zweiter trait), Fehlerzähler, Wiederherstellungspunkt, Vorauswahl (im Fenster).
- apt „erst zusammen, dann einzeln“ bleibt im Adapter der Quelle.

## Rechteteil

- Über die Grenze gehen nur Kennungen und eine geprüfte Wunschversion.
- Er sucht selbst und installiert nur Bestätigtes; diese Prüfung steht einmal im Kern.
- Er liest nur Einstellungen, die ein Admin ändern kann, oder solche, die ausschließlich einschränken. Jedes System behält genau sein heutiges Verhalten.
- Die Prüfungen der Kennungen (Paketname, Snap-Name, Flatpak-ID, UpdateID, Version) bleiben in den Adaptern.

## Tests

Neue Tests an `kern::ablauf` mit einer Testquelle: Fehler einer Quelle stoppt die anderen nicht, Ausgeschlossenes wird nie installiert, der Rechteteil installiert nur Bestätigtes, abgebrochene Rechteabfrage ergibt keinen Fehlschlag. Alte Tests, die dasselbe an den bisherigen Funktionen prüfen, entfallen.

Nach jedem Schritt, der Fenster oder Rechteteil unter Windows berührt, prüft der Maintainer auf dem Windows-PC: suchen, ein winget-Update, ein Chocolatey-Update mit UAC, UAC abbrechen, „Alle installieren“ im Tray, automatische Updates.

## Reihenfolge

Voraussetzungen: PR #23 gemergt, PR #8 repariert, Doku gemergt. PR #7 (eframe) wartet bis nach dem Umbau.

Zuerst wird der Signaturschlüssel geschützt, weil das nicht vom Umbau abhängt. Danach der Kern, dann die übrigen Workflows, dann das Release 0.4.9. Die Workflows lassen sich auf der neuen Ordnerstruktur sauberer und schneller bauen. Die Schritte stehen als Tickets in `docs/tickets/`. Windows-Testdateien liefert bis dahin der Debug-Build auf `claude/**`-Branches.

## Teil C: weniger UAC-Abfragen (nach dem Umbau, eigenes Release)

Heute teilen sich Chocolatey und Windows Update eine Abfrage. winget läuft aus dem Fenster ohne Adminrechte, deshalb kann jedes für alle Benutzer installierte Programm einzeln fragen.

- winget-Updates für alle Benutzer gehen mit in den Rechteteil: eine Abfrage pro Lauf.
- Updates nur für den angemeldeten Benutzer bleiben ohne Adminrechte, sonst landen sie bei Bestätigung mit einem anderen Admin-Konto im falschen Profil.
- Der Rechteteil bestätigt auch winget-Updates mit einer eigenen Suche und startet winget nur aus `Program Files\WindowsApps`.
- Ist der Geltungsbereich eines Programms unklar, bleibt es beim heutigen Weg.

Vorher auf dem Windows-PC zu klären: ob `winget list --scope machine` und `--scope user` die Programme zuverlässig trennen und wie viele Abfragen heute wirklich erscheinen.

## Teil B: Workflows

1. **Signaturschlüssel abschotten:** GitHub-Umgebung `release`, nur für Tags `v*`, mit Bestätigung vor dem Lauf. Den Schlüssel trägt der Maintainer selbst neu ein, danach wird das Repo-Secret gelöscht.
2. **Regeln im Repo:** `main` nur über PR mit grüner CI; Tags `v*` nur durch Maintainer.
3. **Actions auf feste Commits** pinnen; Dependabot hält sie aktuell.
4. **Release bricht früh ab:** ein erster kurzer Job prüft, dass der Tag auf `main` liegt, zur Version passt und der CHANGELOG-Abschnitt existiert.
5. **Kein Build-Cache** in Release-Builds.
6. **Schneller:** nichts ohne Grund doppelt bauen oder testen; Laufzeiten vorher und nachher messen.

   **Testdateien je PR:** der Debug-Build läuft auch bei Pull Requests, damit sich jeder Schritt auf dem Windows-PC testen lässt.
7. **Keine doppelten CI-Läufe:** Push-Läufe nur für `main`, sonst über den PR.
8. **Kleinkram:** `ubuntu-24.04` für das `.deb`, `timeout-minutes` überall, `persist-credentials: false`, `--locked` auch im Debug-Build.

Nicht enthalten: Signiert wird weiter mit der frisch gebauten EXE, die damit den Schlüssel sieht. Ein getrenntes kleines Signierwerkzeug wäre ein eigener Schritt.

Die Punkte 1 und 2 ändern Repository-Einstellungen. Das geschieht gemeinsam mit dem Maintainer.
