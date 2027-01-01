# Private Fehlerberichte und öffentliche Sammel-Issues

## Einrichten

Vorgesehen ist ein eigenes Supabase-Projekt `update-agent-reports` in Frankfurt (eu-central-1). Für die Einrichtung werden die Supabase CLI mit Zugriff auf das Projekt und die GitHub CLI mit Schreibzugriff auf Actions-Secrets und Repository-Variablen benötigt.

1. Ein leeres Projekt anlegen und die 20-stellige Projektkennung aus den Projekteinstellungen übernehmen. Nur Maintainer dürfen die Daten im Dashboard lesen. Das Schema `ua_privat` nicht in die Liste der über die Data API freigegebenen Schemas aufnehmen.
2. Nach `supabase login` und `gh auth login` im Repository `bash supabase/einrichten.sh <Projektkennung>` ausführen. Die CLI kann nach dem Datenbankpasswort fragen. Der Befehl spielt die Migration ein, stellt die Funktion `reports` bereit und erzeugt bei jeder Ausführung einen neuen gemeinsamen Worker-Schlüssel. Bei einem Abbruch nach der Rotation die Einrichtung erneut ausführen. Für spätere reine Funktionsupdates genügt `supabase functions deploy reports --project-ref <Projektkennung>`.
3. Prüfen, dass der Workflow „Fehlerberichte bündeln“ auf `main` läuft. Er wird stündlich ausgelöst und lässt sich manuell starten. Der nächste Windows-Build kompiliert nur die öffentliche Variable `REPORT_PROJECT_REF` ein. Vor einem Release im Dialog prüfen, dass „Privat senden“ erscheint. Für einen Test mit echten Diensten ausschließlich synthetische Daten und eine einzelne Kennung verwenden.

## Server nach dem Build für v0.5.0 aktivieren

Auch `v0.5.0-early` sucht die Freigabe am Tag `v0.5.0` ohne Kanalsuffix. Solange dieses Release fehlt, funktioniert die nachträgliche Aktivierung über diesen Workflow nicht. Für den nächsten Early-Access-Build vorab `REPORT_PROJECT_REF` setzen.

Wurde v0.5.0 ohne Projektkennung gebaut, nach der Einrichtung den Workflow „Berichtsserver für v0.5.0 freischalten“ mit `gh workflow run berichtsziel.yml --ref v0.5.0` starten. Ein Maintainer prüft die Projektkennung und bestätigt die geschützte Umgebung `release`. Der Workflow prüft die Ablehnung einer Meldung ohne Kennung und signiert ausschließlich eine validierte Projektkennung für diese Version. Er hängt `berichte.json` einmalig an das bestehende Release an. Die Programme, OTA-Manifeste und die Kanalwahl bleiben unverändert.

Unter Windows ruft „Privaten Versand prüfen“ diese Datei anhand der eingebauten Version ab. Der Agent prüft Signatur und Projektkennung vor dem Anzeigen von „Privat senden“. Die Freigabe wird nur für die laufende Sitzung gehalten. Eine fehlende oder ungültige Freigabe sendet keine Daten. Der GitHub-Entwurf bleibt eine getrennte manuelle Option.

Der Worker verwendet das kurzlebige `GITHUB_TOKEN` mit `issues: write`. Das zufällige `REPORT_WORKER_TOKEN` liegt als Secret bei GitHub und in der Edge Function. Der Supabase-Service-Schlüssel bleibt in der Edge Function. Die Funktion erwartet die standardmäßig bereitgestellten Variablen `SUPABASE_URL` und `SUPABASE_SERVICE_ROLE_KEY`. Bei deaktivierten Legacy-Schlüsseln muss die serverseitige Authentifizierung vor der Inbetriebnahme angepasst werden.

## Datenfluss

Der Windows-Dialog sendet nach Bestätigung ausschließlich den angezeigten Text per HTTPS an `/functions/v1/reports`. Die Kennung muss in der Vorschau stehen. Der Prozess übergibt den Text über die Standardeingabe. Es gibt keine automatische Übertragung im Hintergrund, keine Weiterleitung und keinen Wechsel zu GitHub bei einem Sendefehler. Ohne konfiguriertes Projekt bleibt der frühere, ausdrücklich öffentliche GitHub-Entwurf erhalten.

Die Funktion ersetzt die Kennung im gespeicherten Text durch einen Platzhalter. Sie speichert einen Hash für die Zählung und einen zweiten zum Wiedererkennen identischer Übertragungen. Diese Daten sind pseudonym. Benutzer können Beschreibungen, Pfade oder andere persönliche Daten im Freitext übersehen. Daher haben anonyme und angemeldete API-Nutzer weder Lesezugriff noch direkte Schreibrechte. Infrastrukturprotokolle und Sicherungen unterliegen den Aufbewahrungsregeln des Projekts.

Das Backend zählt pro Gruppe drei unterschiedliche Kennungen in einem gleitenden Zeitraum von 720 Stunden. Gleicher Inhalt zählt nur einmal, weitere Texte derselben Kennung erhöhen nur die Meldungszahl. Die Zuordnung nutzt die aktuelle Fehlermeldung und fehlgeschlagene Updates vor dem Logabschnitt. Eindeutige Quellen und HRESULT-Fehlercodes sowie einige feste Fehlerarten wie eine unlesbare Konfiguration sind gruppierbar. Nicht erkannte oder widersprüchliche Codes bleiben zur manuellen Sichtung privat. Die Heuristik kann verschiedene Ursachen mit demselben Fehlercode zusammenfassen.

Im SQL-Editor lassen sich die Gruppen und Einzelberichte für berechtigte Maintainer prüfen.

```sql
select b.gruppe, count(*) as meldungen, count(distinct b.kennung) as kennungen,
       max(b.eingang) as zuletzt, g.issue
from ua_privat.berichte b left join ua_privat.gruppen g using (gruppe)
where b.eingang >= now() - interval '720 hours'
group by b.gruppe, g.issue order by zuletzt desc;
```

Der Worker löscht bei jedem Abruf Rohberichte älter als 30 Tage. Bei ausgefallenem Workflow verzögert sich die Löschung. Die Gruppenzuordnung bleibt bestehen. Eine Reservierung läuft nach 20 Minuten ab. Vor dem Anlegen sucht der Worker auch in geschlossenen Bot-Issues nach dem Gruppenmarker. Das Issue beschreibt den Stand beim Erreichen der Schwelle. Spätere Meldungen öffnen kein weiteres Issue und ändern keinen manuell bearbeiteten Text.

Der öffentliche Eingang ist für Meldungen ohne Konto vorgesehen. Eine Kennung ist zurücksetzbar und kein Nachweis eines eigenen Geräts. Es gelten 32 KiB pro Bericht, höchstens zehn neue Meldungen pro Kennung und 500 insgesamt pro Stunde sowie 8000 gespeicherte Berichte. Bei Erreichen der Grenzen antwortet die Funktion mit HTTP 429. Pro Lauf wird maximal eine Gruppe veröffentlicht. Für einen größeren Rollout zusätzlich Missbrauch und Kontingente überwachen und gegebenenfalls den Eingang am Gateway begrenzen.

## Tests

`node --test supabase/tests/*.test.mjs` testet die HTTP-Verarbeitung und den GitHub-Ablauf mit simulierten Diensten. Die CI spielt die Migration und `supabase/tests/berichte.sql` in einer frischen PostgreSQL-Datenbank mit den Rollen `anon`, `authenticated` und `service_role` ein. Die SQL-Tests ausschließlich in einer leeren Testdatenbank ausführen.

## Interne Ansicht

Die [interne Website](../../intern/README.md) zeigt Gruppen und Tageszahlen nach Anmeldung. Für Berichtstexte ist eine zusätzliche Freigabe nötig. Die Rollenprüfungen stehen in `supabase/tests/intern.sql`.
