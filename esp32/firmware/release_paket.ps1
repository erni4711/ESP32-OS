# Release-Paket (O8) lokal bauen – veröffentlicht nichts.
#
#   powershell -File esp32\firmware\release_paket.ps1 -Version <Version>
#   (<Version> = VERSION in desktop\src\shell.rs, siehe 3.)
#
# 1. Baut ESP32-OS, Doom und Quake mit `bauen_flashen.ps1 -Release -NurBauen`
#    (lehnt WLAN-Zugangsdaten, Entwicklungs-Schalter und Spieldaten ab und
#    prüft die fertigen Abbilder darauf, siehe dort).
# 2. Legt unter `release\v<Version>\` (nicht im Repo, .gitignore) ab:
#    - esp32os.bin, doomapp.bin, quakeapp.bin (App-Abbilder),
#    - bootloader.bin (ESP-IDF, mit Rollback), partition-table.bin,
#      otadata-leer.bin (8 KB 0xFF: Start aus Platz A nach dem Aufspielen),
#    - esp32os.bin.sha256 (für Updates über WLAN, U1) und SHA256SUMS,
#    - manifest.json für den Web-Flasher (docs/flasher/, Offsets wie
#      partitions.csv),
#    - dieselben Dateien für das Guition mit „guition-“ davor (eigene
#      guition-SHA256SUMS, guition-esp32os.bin.sha256, guition-manifest.json).
#    Der Web-Flasher (GitHub Pages) holt die Dateien aus dem Release
#    (.github/workflows/flasher.yml), sie liegen nicht im Repo. Nach dem
#    Veröffentlichen: gh workflow run flasher.yml --ref main
# 3. Prüft, dass die eingebaute Version (desktop/src/shell.rs, VERSION) mit
#    -Version beginnt – sonst meldete das Update über WLAN eine falsche
#    Version.
# 4. Prüft, dass jedes Abbild in seinen Platz passt (partitions.csv; beim
#    Guition prüft das werkzeuge\guition_release.py).
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+(\.\d+)?$')][string]$Version
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

$shell = Get-Content -Raw -Encoding UTF8 (Join-Path $repo 'esp32\desktop\src\shell.rs')
if ($shell -notmatch 'pub const VERSION: &str = "([^"]+)"') { throw 'VERSION in shell.rs nicht gefunden' }
$eingebaut = $Matches[1]
if ($eingebaut -ne $Version -and -not $eingebaut.StartsWith("$Version ")) {
    throw "Eingebaute Version '$eingebaut' passt nicht zu -Version $Version (shell.rs VERSION vor dem Release setzen)"
}

& powershell -NoProfile -File (Join-Path $PSScriptRoot 'bauen_flashen.ps1') -Release -NurBauen
if ($LASTEXITCODE -ne 0) { throw 'Release-Bau fehlgeschlagen' }

$ziel = Join-Path $repo "release\v$Version"
if (Test-Path $ziel) { Remove-Item -Recurse -Force $ziel }
New-Item -ItemType Directory -Force $ziel | Out-Null
# Grösse der Plätze aus partitions.csv: ein zu grosses Abbild überschriebe
# beim Aufspielen den nächsten Platz und startete nicht
$platz = @{}
foreach ($z in Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot 'partitions.csv')) {
    $f = $z.Split(',').Trim()
    if ($f.Count -ge 5 -and $f[1] -eq 'app') { $platz[$f[0]] = [Convert]::ToInt64($f[4], 16) }
}
foreach ($a in @(('esp32os', 'esp32os_a'), ('doomapp', 'doomapp'), ('quakeapp', 'quakeapp'))) {
    $quelle = "C:\eo\$($a[0]).bin"
    $g = (Get-Item $quelle).Length
    $max = $platz[$a[1]]
    if (-not $max) { throw "partitions.csv: Platz $($a[1]) fehlt" }
    if ($g -gt $max) { throw "$($a[0]).bin: $g Byte passen nicht in $($a[1]) ($max Byte) - kein Paket" }
    Copy-Item $quelle (Join-Path $ziel "$($a[0]).bin") -Force
}
$boot = Get-ChildItem C:\eo\riscv32imafc-esp-espidf\release\build\esp-idf-sys -Filter bootloader.bin -Recurse |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $boot) { throw 'bootloader.bin nicht gefunden' }
Copy-Item $boot.FullName (Join-Path $ziel 'bootloader.bin') -Force
espflash partition-table (Join-Path $PSScriptRoot 'partitions.csv') --to-binary --output (Join-Path $ziel 'partition-table.bin')
if ($LASTEXITCODE -ne 0) { throw 'Partitionstabelle fehlgeschlagen' }
[IO.File]::WriteAllBytes((Join-Path $ziel 'otadata-leer.bin'), [byte[]](,0xFF * 8192))

# Prüfsummen
$summen = foreach ($d in Get-ChildItem $ziel -File | Sort-Object Name) {
    '{0}  {1}' -f (Get-FileHash $d.FullName -Algorithm SHA256).Hash.ToLower(), $d.Name
}
[IO.File]::WriteAllText((Join-Path $ziel 'SHA256SUMS'), (($summen -join "`n") + "`n"))
$app = ($summen | Where-Object { $_ -like '*  esp32os.bin' })
[IO.File]::WriteAllText((Join-Path $ziel 'esp32os.bin.sha256'), "$app`n")

# Manifest für ESP Web Tools (docs/flasher/index.html): Offsets wie partitions.csv,
# Bootloader des ESP32-P4 bei 0x2000, Partitionstabelle bei 0x8000
$teile = @(
    @{ path = 'bootloader.bin'; offset = 0x2000 },
    @{ path = 'partition-table.bin'; offset = 0x8000 },
    @{ path = 'otadata-leer.bin'; offset = 0x10000 },
    @{ path = 'esp32os.bin'; offset = 0x20000 },
    @{ path = 'doomapp.bin'; offset = 0xC00000 },
    @{ path = 'quakeapp.bin'; offset = 0xE00000 }
)
$manifest = [ordered]@{
    name = 'ESP32-OS'
    version = $Version
    new_install_prompt_erase = $true
    builds = @([ordered]@{ chipFamily = 'ESP32-P4'; parts = $teile })
}
[IO.File]::WriteAllText((Join-Path $ziel 'manifest.json'), ($manifest | ConvertTo-Json -Depth 5))

# Guition JC4880P443C_I_W im selben Paket (Auftrag 6.12.): alle Namen mit
# „guition-“, eigene guition-SHA256SUMS und guition-esp32os.bin.sha256 – der
# Updater jedes Boards nimmt nur seine eigenen Dateien
# (werkzeuge/guition_release.py prüft die Abbilder wie oben)
& powershell -NoProfile -File (Join-Path $PSScriptRoot 'bauen_flashen.ps1') -Board guition -Release -NurBauen
if ($LASTEXITCODE -ne 0) { throw 'Release-Bau Guition fehlgeschlagen' }
$gboot = Get-ChildItem C:\eo_guition\riscv32imafc-esp-espidf\release\build\esp-idf-sys -Filter bootloader.bin -Recurse |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $gboot) { throw 'bootloader.bin (Guition) nicht gefunden' }
& python -I (Join-Path $PSScriptRoot 'werkzeuge\guition_release.py') $Version C:\eo_guition $gboot.FullName $ziel
if ($LASTEXITCODE -ne 0) { throw 'Guition-Dateien fehlgeschlagen' }
Get-ChildItem $ziel | Format-Table Name, Length -AutoSize | Out-String | Write-Host

Write-Host "Release-Paket fertig: $ziel (nichts veröffentlicht)"
