# Extremtest am Board (Auftrag 6.12., Teil 1)
#
# Baut ESP32-OS, Doom und Quake mit dem Autopilot aus extrem_autopilot.txt
# (erzeugt vom PC-Test desktop/tests/extrem.rs mit EXTREM_AUTOPILOT_NEU=1 und
# EXTREM_MINUTEN, fester Seed), schreibt sie aufs Board, startet die lokale
# Testquelle für den App-Store (Doom entfernen und neu installieren),
# schneidet das Log mit (Fotos an jedem Prüfpunkt, Wiederverbinden nach den
# Spiel-Neustarts) und wertet aus (extrem_auswertung.py).
#
# Testdaten legt die Firmware selbst nach ESP32-OS/Extremtest der SD-Karte
# (ESP32OS_EXTREM, Reste früherer Läufe nur dort und im Papierkorb mit
# Herkunft Extremtest). Andere Daten der Karte bedient der Test nicht.
#
#   powershell -File esp32\werkzeuge\board\extrem_lauf.ps1 -Ziel C:\pfad\x1 -Board guition -Port COM6
param(
    [Parameter(Mandatory)][string]$Ziel,
    [ValidateSet('waveshare', 'guition')][string]$Board = 'guition',
    [string]$Port = 'COM6',
    # Zuschlag zur Ablaufzeit (Starts, Spiel-Neustarts, Fotos – 2 h: ~80
    # Neustarts und ~240 Fotos, Lauf 6.12.: 600 s reichten nicht), Sekunden
    [int]$Zuschlag = 1500,
    # ohne Bauen/Aufspielen (Firmware ist schon drauf)
    [switch]$OhneBau,
    # nur bauen und aufspielen, nicht mitschneiden (Vorbereitung, z. B. WAD senden)
    [switch]$NurAufspielen,
    # auch die Doom-WAD schicken (Guition: WAD nur auf der SD-Karte)
    [switch]$WadSenden,
    # danach die normale Firmware (ohne Autopilot) aufspielen
    [switch]$Normal,
    [int]$QuellPort = 8765,
    # Ordner mit extrem_autopilot.txt, extrem_ende_ms.txt, extrem_erwartung.txt
    [string]$Ablauf = ''
)
$env:PYTHONIOENCODING = 'utf-8'
# Standard: dieser Ordner ($PSScriptRoot ist im param-Block von PowerShell 5 leer)
if (-not $Ablauf) { $Ablauf = $PSScriptRoot }
$esp32 = Resolve-Path "$PSScriptRoot\..\.."
New-Item -ItemType Directory -Force $Ziel | Out-Null
$eo = if ($Board -eq 'guition') { 'C:\eo_guition' } else { 'C:\eo' }
$praefix = if ($Board -eq 'guition') { 'guition-' } else { '' }
$version = (Select-String -Path "$esp32\desktop\src\shell.rs" -Pattern 'pub const VERSION: &str = "(.+)"').Matches[0].Groups[1].Value

function Umgebung-Leeren {
    Get-ChildItem Env: | Where-Object { $_.Name -like 'ESP32OS_*' -or $_.Name -like 'KONSOLE_*' } |
        ForEach-Object { Remove-Item "Env:$($_.Name)" }
}

# PC-Adresse im WLAN (für die Testquelle)
$ip = python -c "import socket;s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);s.connect(('10.255.255.255',1));print(s.getsockname()[0])"
$quelle = "http://${ip}:$QuellPort"
$ende_ms = [int](Get-Content "$Ablauf\extrem_ende_ms.txt")

if (-not $OhneBau) {
    Umgebung-Leeren
    # Ablauf von der SD-Karte (im Guition-Abbild ist dafür kein Platz),
    # unten per WLAN in den Testordner geschickt
    # Die Tipps gelten für den Stil „KolibriOS“ (Vorgabe am Gerät) – im Testbuild
    # fest, ohne die Wahl am Board zu ändern
    $env:ESP32OS_STIL_TEST = '2'
    $env:ESP32OS_AUTOPILOT_SD = '/sdcard/ESP32-OS/Bild_Test/extrem_autopilot.txt'
    $env:ESP32OS_EXTREM = '1'
    # Testdateien per WLAN annehmen (datei_senden.py, nur Testordner Bild_Test):
    # so kommt die Doom-WAD auf die SD-Karte des Guition
    $env:ESP32OS_DATEI_EMPFANG = '1'
    # nach dem vollen Aufspielen (Guition: neue Partitionstabelle) keine Ersteinrichtung
    $env:ESP32OS_SETUP_ERLEDIGT = '1'
    $env:ESP32OS_UPDATE_QUELLE = $quelle
    # Doom/Quake kurz spielen (Mitte antippen), dann Home (30, 30)
    $env:ESP32OS_SPIEL_TIPPEN = '5:240:200,7:240:200,9:240:200,11:240:200,13:240:200,18:30:30'
    & powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Port $Port -Wlan -Anhalten *> "$Ziel\bau.log"
    $rc = $LASTEXITCODE
    Umgebung-Leeren
    if ($rc -ne 0) { "BAU FEHLER $rc (siehe $Ziel\bau.log)"; exit 1 }
}
if ($NurAufspielen) { "aufgespielt (Board angehalten)"; exit 0 }

# Ablauf und Testdateien per WLAN in den Testordner Bild_Test schicken
# (datei_senden.py; die Firmware nimmt nur dort an und verschiebt die
# Testdateien beim nächsten Start nach ESP32-OS/Extremtest, die WAD nach
# ESP32-OS/doom). Das Board startet dafür einmal, die IP steht im Log.
$sendelog = "$Ziel\senden_log.txt"
$mit = Start-Process python -ArgumentList @('-u', "`"$esp32\firmware\bildschirmfoto.py`"", '240', "`"$Ziel\fotos_senden`"", $Port, '--reset') `
    -RedirectStandardOutput $sendelog -RedirectStandardError "$Ziel\senden_fehler.txt" -PassThru -NoNewWindow
$boardip = $null
for ($i = 0; $i -lt 90 -and -not $boardip; $i++) {
    Start-Sleep -Seconds 1
    $m = Select-String -Path $sendelog -Pattern 'WLAN: verbunden.*IP (\d+\.\d+\.\d+\.\d+)' -Encoding UTF8 -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($m) { $boardip = $m.Matches[0].Groups[1].Value }
}
if (-not $boardip) { Stop-Process $mit -Force -ErrorAction SilentlyContinue; "KEINE BOARD-IP im Log ($sendelog)"; exit 1 }
$senden = @(
    @("$Ablauf\extrem_autopilot.txt", 'extrem_autopilot.txt'),
    @("$esp32\desktop\tests\pdf\quickstart.pdf", 'quickstart.pdf'),
    @("$esp32\desktop\tests\bilder\foto.jpg", 'foto.jpg'),
    @("$esp32\desktop\tests\daten\Testmelodie.mid", 'Testmelodie.mid'),
    @("$esp32\desktop\tests\daten\cc0_daring_heart.ogg", 'daring_heart.ogg')
)
if ($WadSenden) { $senden += , @("$esp32\doom\wad\DOOM1.WAD", 'DOOM1.WAD') }
$fehler = 0
foreach ($d in $senden) {
    & python "$esp32\firmware\werkzeuge\datei_senden.py" $boardip $d[0] $d[1] *>> "$Ziel\senden.txt"
    if ($LASTEXITCODE -ne 0) { $fehler++ }
}
Stop-Process $mit -Force -ErrorAction SilentlyContinue
if ($fehler) { "SENDEN: $fehler Dateien fehlgeschlagen (siehe $Ziel\senden.txt)"; exit 1 }
"Gesendet an $boardip`: $($senden.Count) Dateien"

# Testquelle: nur das Doom-Abbild dieses Boards samt Prüfsummen; Tag =
# laufende Version (kein Update angeboten)
$q = "$Ziel\quelle"
Remove-Item -Recurse -Force $q -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $q | Out-Null
Copy-Item "$eo\doomapp.bin" "$q\${praefix}doomapp.bin"
$server = Start-Process python -ArgumentList @("-u", "`"$PSScriptRoot\update_testquelle.py`"", "`"$q`"", '--port', $QuellPort, '--tag', "v$version") `
    -RedirectStandardOutput "$Ziel\quelle_log.txt" -RedirectStandardError "$Ziel\quelle_fehler.txt" -PassThru -NoNewWindow

$sek = [int]($ende_ms / 1000) + $Zuschlag
"Start $(Get-Date -Format s): $Board an $Port, $sek s, Quelle $quelle (Tag v$version)"
try {
    cmd /c "python -u `"$esp32\firmware\bildschirmfoto.py`" $sek `"$Ziel\fotos`" $Port --reset --name extrem > `"$Ziel\board_log.txt`" 2>&1"
} finally {
    Stop-Process $server -Force -ErrorAction SilentlyContinue
}
& python "$esp32\firmware\werkzeuge\log_schwaerzen.py" "$Ziel\board_log.txt"
& python "$PSScriptRoot\extrem_auswertung.py" "$Ziel\board_log.txt" "$Ablauf\extrem_erwartung.txt" "$Ziel\auswertung.txt"
$ergebnis = $LASTEXITCODE

if ($Normal) {
    & powershell -NoProfile -File "$esp32\firmware\bauen_flashen.ps1" -Board $Board -Port $Port *> "$Ziel\bau_normal.log"
    if ($LASTEXITCODE -ne 0) { "NORMALE FIRMWARE NICHT GESCHRIEBEN (siehe $Ziel\bau_normal.log)"; exit 1 }
}
exit $ergebnis
