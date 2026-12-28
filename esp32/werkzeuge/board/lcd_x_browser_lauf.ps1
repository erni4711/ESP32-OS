# LCD-X: Start von Einstellungen und Browser mit begrenztem Programm-Pool.
# Zuerst einen Test-Build mit diesen Umgebungsvariablen erstellen und nach
# ausdrücklicher Freigabe auf esp32os_a flashen:
# Normalen LCD-X-Desktop verwenden; keine alten Native/Direct-Flags setzen.
#   ESP32OS_AUTOPILOT=12000:!start einstellungen,19000:!pruef 97,22000:!ende einstellungen,28000:!start browser,43000:!pruef 99
# Danach dieses Skript mit -Port COM3 ausführen. Es setzt das Board zurück,
# flasht aber nichts. Der Browser kann dabei seine Startseite laden und den
# Verlauf ändern. Anschliessend normale Firmware ohne Autopilot aufspielen.
param([string]$Port = 'COM3')

$ErrorActionPreference = 'Stop'
$serial = [System.IO.Ports.SerialPort]::new($Port, 115200, [System.IO.Ports.Parity]::None, 8, [System.IO.Ports.StopBits]::One)
$serial.DtrEnable = $false
$serial.RtsEnable = $false
$text = [System.Text.StringBuilder]::new()
try {
    $serial.Open()
    $serial.RtsEnable = $true
    Start-Sleep -Milliseconds 150
    $serial.RtsEnable = $false
    $end = [DateTime]::UtcNow.AddSeconds(75)
    while ([DateTime]::UtcNow -lt $end) {
        [void]$text.Append($serial.ReadExisting())
        if ($text.ToString() -match 'PRUEFPUNKT 99[^\r\n]*') { break }
        Start-Sleep -Milliseconds 100
    }
} finally {
    if ($serial.IsOpen) { $serial.Close() }
    $serial.Dispose()
}

$capture = $text.ToString()
$settings = [regex]::Match($capture, 'Autopilot: Start einstellungen\s*:\s*(-?\d+)')
$settingsCheckpoint = [regex]::Match($capture, 'PRUEFPUNKT 97[^\r\n]*')
$browser = [regex]::Match($capture, 'Autopilot: Start browser\s*:\s*(-?\d+)')
$browserCheckpoint = [regex]::Match($capture, 'PRUEFPUNKT 99[^\r\n]*')
$crash = [regex]::IsMatch($capture, '(?i)ABSTURZ: Programm (browser|einstellungen)|Guru Meditation|panic')
if (-not $settings.Success -or -not $settingsCheckpoint.Success -or -not $browser.Success -or -not $browserCheckpoint.Success) {
    Write-Output 'FEHLER: Start oder Prüfpunkt fehlt im Log.'
    exit 1
}
$settingsVisible = $settingsCheckpoint.Value -match 'programme \[[^\]]*"einstellungen"'
$browserVisible = $browserCheckpoint.Value -match 'programme \[[^\]]*"browser"'
if ([int]$settings.Groups[1].Value -le 0 -or -not $settingsVisible -or
    [int]$browser.Groups[1].Value -le 0 -or -not $browserVisible -or $crash) {
    Write-Output ("FEHLER: Einstellungen sichtbar={0}, Browser sichtbar={1}, Absturz={2}" -f $settingsVisible, $browserVisible, $crash)
    exit 1
}
Write-Output 'Einstellungen und Browser wurden nacheinander geöffnet.'
