# Windows-Datenablage

1. Installationsordner und Aufgabenplanung schützen. Für bestehende Windows-Profile bei Installation und Update isolierte Datenordner mit begrenzten Dateirechten anlegen.
2. Bekannte Dateien aus AppData ohne Überschreiben übernehmen, alte Dateien als Sicherung erhalten. Ohne eingerichteten Ordner bisherige Pfade weiterverwenden.
3. Deinstallation auf Programmdateien beschränken. Bei --purge nur bekannte Dateien des eigenen Kontos entfernen.
4. Rechte, Migration und Löschverhalten mit Windows-Tests abdecken und Pfade dokumentieren.
5. Versioniertes system.json für die geschützte Kanalwahl auf beiden Plattformen einführen. Persönliche config.json und veränderliche state.json getrennt halten. Alte Formate lesen und keine fremden Schemaversionen überschreiben.
