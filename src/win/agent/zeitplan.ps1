# Die Aufgabenplanung liefert lokale Datumswerte und sprachunabhängige XML-Felder.
$dienst = New-Object -ComObject 'Schedule.Service'
$dienst.Connect()
$ordner = $dienst.GetFolder('\')
try {
    $aufgabe = $ordner.GetTask('UpdateAgent')
} catch {
    # PowerShell kann den COM-Fehler in eine weitere Ausnahme einbetten.
    for ($fehler = $_.Exception; $null -ne $fehler; $fehler = $fehler.InnerException) {
        if ($fehler.HResult -eq -2147024894) { # HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
            'null'
            return
        }
    }
    throw
}

function Zeitpunkt($wert) {
    # Ohne Lauf liefert Windows unter anderem den 30.12.1899.
    if ($wert -and $wert.Year -ge 2000) {
        $wert.ToString('dd.MM.yyyy HH:mm', [Globalization.CultureInfo]::InvariantCulture)
    }
}

$xml = [xml]$aufgabe.Xml
$termine = @(
    foreach ($t in $xml.Task.Triggers.ChildNodes) {
        # Nur die vom Agenten unterstützten Intervalle ins Formular übernehmen.
        $tag = 'unbekannt'
        if ($t.LocalName -eq 'CalendarTrigger' -and $t.Enabled -ne 'false' -and
            !$t.EndBoundary -and !$t.Repetition -and (!$t.RandomDelay -or $t.RandomDelay -eq 'PT0S')) {
            if ($null -ne $t.ScheduleByDay -and (!$t.ScheduleByDay.DaysInterval -or $t.ScheduleByDay.DaysInterval -eq '1')) {
                $tag = 'taeglich'
            } elseif ((!$t.ScheduleByWeek.WeeksInterval -or $t.ScheduleByWeek.WeeksInterval -eq '1') -and
                      $t.ScheduleByWeek.DaysOfWeek.ChildNodes.Count -eq 1) {
                $tag = $t.ScheduleByWeek.DaysOfWeek.FirstChild.LocalName
            }
        }
        @{ tag = $tag; start = [string]$t.StartBoundary }
    }
)
ConvertTo-Json -Compress -Depth 4 -InputObject @{
    aktiv = $aufgabe.Enabled
    termine = $termine
    naechster = Zeitpunkt $aufgabe.NextRunTime
    letzter = Zeitpunkt $aufgabe.LastRunTime
    ergebnis = $aufgabe.LastTaskResult
    verpasst = $aufgabe.NumberOfMissedRuns
}
