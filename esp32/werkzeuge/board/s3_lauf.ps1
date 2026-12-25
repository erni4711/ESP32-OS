# S3 am Board: Bildrate der Oberfläche (Autopilot aus s3_autopilot.txt,
# erzeugt vom PC-Test desktop/tests/fps_lauf.rs mit S3_AUTOPILOT_NEU=1:
# Ruhe, Startmenü, Fenster auf/zu, Dateimanager wischen, Tastatur in den
# Notizen, Browser wischen). Auswertung je Phase mit s3_auswertung.py aus
# den Log-Zeilen „Desktop: … Bilder/s neu“. Danach normale Firmware.
#
#   powershell -File esp32\werkzeuge\board\s3_lauf.ps1 -Ziel C:\pfad\s3 -Bezeichnung nachher
param(
    [Parameter(Mandatory)][string]$Ziel,
    [string]$Port = 'COM3',
    [string]$Bezeichnung = ''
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
$env:ESP32OS_AUTOPILOT_DATEI = (Resolve-Path "$PSScriptRoot\s3_autopilot.txt").Path
# Laufzeit: Ende der letzten Phase + 25 s Reserve
$ende = (Get-Content "$PSScriptRoot\s3_phasen.txt" | Select-Object -Last 1).Split(' ')[2]
$sek = [int]([int]$ende / 1000) + 25
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Nur esp32os -Port $Port -Anhalten *> "$Ziel\bau.log"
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
$zeilen = @("S3 Bildrate $Bezeichnung $(Get-Date -Format s), Port $Port")
$summe = 0
foreach ($k in $muster.Keys) {
    $n = @($log | Select-String -Pattern $muster[$k]).Count
    # der erste Boot-ROM-Start ist der Reset zu Beginn
    if ($k -eq 'Neustart (Boot-ROM)') { $n = [Math]::Max(0, $n - 1) }
    $zeilen += ('{0,-30} {1}' -f $k, $n)
    $summe += $n
}
$zeilen += "Summe: $summe"
$zeilen += (& python "$PSScriptRoot\s3_auswertung.py" "$Ziel\board_log.txt" "$PSScriptRoot\s3_phasen.txt" $Bezeichnung)
$zeilen | Set-Content "$Ziel\auswertung.txt" -Encoding UTF8
$zeilen

# Board wieder mit der normalen Firmware (ohne Autopilot)
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Nur esp32os -Port $Port *> "$Ziel\bau_normal.log"
if ($LASTEXITCODE -ne 0) { "NORMALE FIRMWARE NICHT GESCHRIEBEN (siehe $Ziel\bau_normal.log)"; exit 1 }
if ($summe -ne 0) { exit 2 }
"FERTIG: 0 Abstürze"
