# Q2.1 am Board: Schnelltippen auf der Bildschirmtastatur (Autopilot aus
# q21_autopilot.txt, erzeugt vom PC-Test desktop/tests/tastatur_schnell.rs
# mit Q21_AUTOPILOT_NEU=1: Startmenü → Notizen, Textfeld, dann 20 Tasten/s,
# zwei Finger, Tippen direkt nach Shift/123; die Notiz wird nicht
# gespeichert). Fotos zu den Zeiten in -Fotos (s). Danach normale Firmware.
#
#   powershell -File esp32\werkzeugeoard\q21_lauf.ps1 -Ziel C:\pfad\q21
param(
    [Parameter(Mandatory)][string]$Ziel,
    [string]$Port = 'COM3',
    # Board (PR #3): waveshare oder guition (Guition: -Port des USB-Serial/JTAG)
    [ValidateSet('waveshare', 'guition')][string]$Board = 'waveshare',
    # Testnetz aus wlan.local (nur der Autopilot-Lauf, nie im Repo)
    [switch]$Wlan,
    [string]$Fotos = '10,60,120',
    # Q2.1 (29.11.): in der Adressleiste des Browsers tippen (startet nach
    # dem WLAN mit -Seite), Autopilot q21_browser_autopilot.txt
    [switch]$Browser,
    [string]$Seite = 'https://html.duckduckgo.com/html/',
    # Autopilot-Name (Standard q21 bzw. q21_browser), z. B. q21_feld (Seite:
    # q21_feldseite.html als data:-URL, voll prozentkodiert, über -Seite)
    [string]$Name = ''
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
$name = if ($Name) { $Name } elseif ($Browser) { 'q21_browser' } else { 'q21' }
if ($Browser) { $env:ESP32OS_START_NACH_WLAN = "browser $Seite" }
# Die Tipps gelten für den Stil „KolibriOS“ (Vorgabe am Gerät) – im Testbuild
# fest, ohne die Wahl am Board zu ändern
$env:ESP32OS_STIL_TEST = '2'
$env:ESP32OS_AUTOPILOT_DATEI = (Resolve-Path "$PSScriptRoot\${name}_autopilot.txt").Path
$ende = [int](Get-Content "$PSScriptRoot\${name}_ende_ms.txt" -Raw).Trim()
# Schlussfoto nach dem Ende des Autopiloten
$fotoliste = "$Fotos,$([int]($ende / 1000) + 5)"
$env:KONSOLE_BILDER = $fotoliste
$sek = [int]($ende / 1000) + 30
# je Foto ~8 s Übertragung, die der Autopilot anhält (foto::pause_us)
$sek += 8 * $fotoliste.Split(",").Count
# -Wlan als eigenes Argument (powershell -File kennt -Schalter:$false nicht)
$wl = @(); if ($Wlan) { $wl = @('-Wlan') }
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Nur esp32os -Port $Port -Anhalten @wl *> "$Ziel\bau.log"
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
    'Stapelüberlauf/Wächter'      = 'stack overflow|Stack canary|Task watchdog|Interrupt wdt|task_wdt'
}
$zeilen = @("Q2.1 Schnelltippen $(Get-Date -Format s), Port $Port")
$summe = 0
foreach ($k in $muster.Keys) {
    $n = @($log | Select-String -Pattern $muster[$k]).Count
    # der erste Boot-ROM-Start ist der Reset zu Beginn
    if ($k -eq 'Neustart (Boot-ROM)') { $n = [Math]::Max(0, $n - 1) }
    $zeilen += ('{0,-30} {1}' -f $k, $n)
    $summe += $n
}
$zeilen += "Summe: $summe"
$zeilen | Set-Content "$Ziel\auswertung.txt" -Encoding UTF8
$zeilen

# Board wieder mit der normalen Firmware (ohne Autopilot)
& powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Nur esp32os -Port $Port *> "$Ziel\bau_normal.log"
if ($LASTEXITCODE -ne 0) { "NORMALE FIRMWARE NICHT GESCHRIEBEN (siehe $Ziel\bau_normal.log)"; exit 1 }
if ($summe -ne 0) { exit 2 }
"FERTIG: 0 Abstürze"
