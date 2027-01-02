# Update-Agent · Interne Fehlerberichte

Die Oberfläche ist eine eigenständige, nur lesende Website. Sie benötigt keine Änderung an den installierten Windows- oder Linux-Clients. Einzelberichte werden erst beim Öffnen einer Gruppe abgerufen. HTML aus Meldungen wird als Text dargestellt.

## Eigene Berichte lokal lesen

`OFFLINE=1 docker compose -f intern/compose.yaml up --build` startet die lokale Auswertung unter `http://127.0.0.1:3100`. Alternativ `intern/index.html` mit den zugehörigen Dateien direkt öffnen. Die mitgelieferte Konfiguration startet leer. Es werden weder Daten hochgeladen noch Issues angelegt.

Eine eigenständige HTML-Datei lässt sich mit `node intern/server.mjs offline > Update-Agent-Auswertung.html` erzeugen. Sie enthält keine Zugangsdaten und sperrt Netzwerkverbindungen.

Unter Windows in „Info“ den Protokollordner öffnen und `update-agent.log` auswählen oder unter „Verlauf“ die Treffer als JSON speichern und einlesen. Alternativ den gesamten Text aus „Fehlerbericht erstellen“ kopieren und in die Website einfügen. Die Ansicht zeigt Fehler aus den letzten 30 Tagen. Logzeilen ohne Kennung zählen als Einträge und lassen keinen Rückschluss auf die Zahl der Installationen zu. Datumslose Meldungen verwenden den Importzeitpunkt. Doppelte Einträge werden zusammengefasst. Beim Neuladen gehen die lokalen Daten verloren.

## Verfügbarkeit der Daten

Die veröffentlichte Windows-Version `v0.5.0-early` hat keine eingebaute Serveradresse und sucht die Freigabe am Tag `v0.5.0`. Solange diese fehlt, liefert sie keine privaten Berichte an die Website. Lokale Importe bleiben im Browser. Hinweise zur [Freischaltung des Berichtsservers](../docs/entwicklung/berichte.md).

## Freigaben

1. Im [Berichtsprojekt](../docs/entwicklung/berichte.md) mit der Supabase CLI die Migrationen über `supabase db push --linked` einspielen. Der Issue-Worker und die Desktop-Installation bleiben unverändert.
2. In Supabase Auth öffentliche Registrierung deaktivieren. Mitarbeitende per Einladung aufnehmen und die Benutzer-ID nach Einrichtung des Passworts kopieren.
3. Im SQL-Editor die benötigte Lesestufe pro Benutzer freigeben. Die Beispiel-ID ersetzen.

```sql
-- Übersicht ohne Berichtstexte
insert into ua_privat.leserechte(konto)
values ('00000000-0000-0000-0000-000000000001');

-- Nur bei Bedarf zusätzlich Einzelberichte freigeben
update ua_privat.leserechte set einzelberichte = true
where konto = '00000000-0000-0000-0000-000000000001';

-- Zugriff für künftige Abfragen entziehen
delete from ua_privat.leserechte
where konto = '00000000-0000-0000-0000-000000000001';
```

Ohne Freigabe erhält auch ein angemeldetes Konto keine Daten. Die Übersicht enthält weder Berichtstexte noch einzelne Kennungen. Konten mit Detailrechten können personenbezogene Angaben in Freitexten sehen. Die Sitzung liegt nur im Arbeitsspeicher und endet lokal nach höchstens 30 Minuten. Auf gemeinsam benutzten Geräten nach Gebrauch abmelden.

## Bereitstellung

Die Variablen `SUPABASE_PROJECT_REF` (20 Zeichen) und `SUPABASE_PUBLISHABLE_KEY` (beginnt mit `sb_publishable_`) sind öffentlich. Keine Service-Schlüssel, Passwörter oder Worker-Tokens eintragen. Im Livebetrieb `OFFLINE` weglassen.

- Für Sites oder einen statischen internen Host mit Node 22 oder neuer `node intern/server.mjs build` ausführen und nur `intern/dist/` über HTTPS für das interne Team bereitstellen. Keine externe Skript- oder Schriftquelle nötig.
- Für Docker `docker compose -f intern/compose.yaml up --build -d` starten. Der Dienst bindet nur an die lokale Adresse. Für das Team über einen internen HTTPS-Reverse-Proxy bereitstellen.
- Ohne Docker startet `node intern/server.mjs` den Dienst auf Port 3000. Der Server legt keine Benutzerdaten ab.

Der Zeitraum beträgt 720 Stunden, die Tagesbalken zählen nach UTC. Gruppen basieren auf dem Fehlermerkmal und der Quelle. Kennungen sind zurücksetzbar und keine eindeutigen Personen. „Issue erstellt“ zeigt eine Verknüpfung an. Ob das Issue noch offen ist, steht auf GitHub.
