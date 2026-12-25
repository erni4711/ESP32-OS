# Q2.3 am Board: Bildfehler suchen (Autopilot aus q23_autopilot.txt, erzeugt
# vom PC-Test desktop/tests/bildfehler_lauf.rs mit Q23_AUTOPILOT_NEU=1:
# jedes harmlose Programm öffnen, ziehen, schliessen; drei Fenster über die
# Taskleiste schnell wechseln; Startmenü zehnmal schnell auf und zu). Fotos
# zu den Zeiten aus q23_fotos.txt. Im Log zusätzlich der Bildwächter
# („leeres Bild“). Danach normale Firmware.
#
#   powershell -File esp32\werkzeuge\board\q23_lauf.ps1 -Ziel C:\pfad\q23
param(
    [Parameter(Mandatory)][string]$Ziel,
    [ValidateSet('waveshare', 'guition')][string]$Board = 'waveshare',
    [string]$Port = 'COM3'
)
# Logs als UTF-8 (PowerShell 5 schriebe mit *> UTF-16)
$env:PYTHONIOENCODING = 'utf-8'
$esp32 = Resolve-Path "$PSScriptRoot\..\.."
New-Item -ItemType Directory -Force $Ziel | Out-Null

function Umgebung-Leeren {
    Get-ChildItem Env: | Where-Object { $_.Name -like 'ESP32OS_*' -or $_.Name -like 'KONSOLE_*' } |
        ForEach-Object { Remove-Item "Env:$($_.Name)" }
}

Umgebung-Leeren
# Die Tipps gelten für den Stil „KolibriOS“ (Vorgabe am Gerät) – im Testbuild
# fest, ohne die Wahl am Board zu ändern
$env:ESP32OS_STIL_TEST = '2'
$env:ESP32OS_AUTOPILOT_DATEI = (Resolve-Path "$PSScriptRoot\q23_autopilot.txt").Path
$fotos = (Get-Content "$PSScriptRoot\q23_fotos.txt" -Raw).Trim()
$env:KONSOLE_BILDER = $fotos
$sek = [int]($fotos.Split(",")[-1]) + 40
# je Foto ~8 s Übertragung, die der Autopilot anhält (foto::pause_us)
$sek += 8 * $fotos.Split(",").Count
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Nur esp32os -Port $Port -Anhalten *> "$Ziel\bau.log"
$rc = $LASTEXITCODE
Umgebung-Leeren
if ($rc -ne 0) { "BAU FEHLER $rc (siehe $Ziel\bau.log)"; exit 1 }

cmd /c "python `"$esp32\firmware\bildschirmfoto.py`" $sek `"$Ziel`" $Port --reset > `"$Ziel\board_log.txt`" 2>&1"
& python "$esp32\firmware\werkzeuge\log_schwaerzen.py" "$Ziel\board_log.txt"

# Auswertung: Abstürze und Neustarts zählen
$log = Get-Content "$Ziel\board_log.txt" -Encoding UTF8
$muster = [ordered]@{
    'Guru Meditation (CPU-Fehler)' = 'Guru Meditation'
    'abort()'                     = 'abort\(\) was called'
    'Rust-Panik'                  = 'PANIK:'
    'Programm abgestürzt'         = 'ABSTURZ: Programm|abgestürzt|Absturz von'
    'Speicher voll'               = 'Speicher voll|SpeicherVoll|zu wenig Systemspeicher|kein Start'
    'Neustart (Boot-ROM)'         = '^rst:0x'
}
$zeilen = @("Q2.3 Bildfehler $(Get-Date -Format s), Port $Port")
$summe = 0
foreach ($k in $muster.Keys) {
    $n = @($log | Select-String -Pattern $muster[$k]).Count
    # der erste Boot-ROM-Start ist der Reset zu Beginn
    if ($k -eq 'Neustart (Boot-ROM)') { $n = [Math]::Max(0, $n - 1) }
    $zeilen += ('{0,-30} {1}' -f $k, $n)
    $summe += $n
}
$zeilen += "Summe: $summe"
$zeilen += ($log | Select-String -Pattern 'Bildwächter' | ForEach-Object { $_.Line.Trim() })
$zeilen | Set-Content "$Ziel\auswertung.txt" -Encoding UTF8
$zeilen

# Board wieder mit der normalen Firmware (ohne Autopilot)
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Nur esp32os -Port $Port *> "$Ziel\bau_normal.log"
if ($LASTEXITCODE -ne 0) { "NORMALE FIRMWARE NICHT GESCHRIEBEN (siehe $Ziel\bau_normal.log)"; exit 1 }
if ($summe -ne 0) { exit 2 }
"FERTIG: 0 Abstürze"
