# Baut die Firmware und flasht sie: ohne -Board für das Waveshare
# ESP32-P4-WIFI6-Touch-LCD-5, mit -Board guition für das Guition JC4880P443C_I_W.
#
# Drei Programme (eigene App-Partitionen, siehe partitions.csv, seit B0):
# „esp32os“ (ESP32-OS mit Konsole, Pudding-Panik, Würfelwelt; OTA-Platz
# esp32os_a, Updates gehen nach esp32os_b), „doomapp“ und „quakeapp“.
# Standard: alle drei bauen und aufspielen. „factory“ gilt weiter als
# anderer Name für „esp32os“.
#
# Verweigert Windows das Skript: powershell -ExecutionPolicy Bypass -File …
#
#   powershell -File esp32\firmware\bauen_flashen.ps1                 # alle Programme, Anschluss COM3
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Port COM5      # anderer Anschluss
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Board guition  # Guition
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os # 10.1 Zoll, experimentell
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Nur esp32os    # nur eines (esp32os/doomapp/quakeapp)
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Bin hwtest     # Hardware-Test
#   powershell -File esp32\firmware\bauen_flashen.ps1 -NurBauen       # nichts aufspielen
#   powershell -File esp32\firmware\bauen_flashen.ps1 -NativeApps -Nur esp32os -NurBauen
#     Native Apps nur aus vertrauenswuerdiger Quelle; PSRAM-Heap wird ausfuehrbar.
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Monitor 60     # 60 s Log mitschreiben
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Anhalten       # danach nicht starten
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Daten abbild.bin # FAT-Abbild „daten“ aufspielen
#     (Abbild aus werkzeuge\daten_abbild.py; enthält u. a. DOOM1.WAD). Das
#     ersetzt alles im internen Speicher, auch Notizen und Spielstände. Die
#     Quake-PAK liegt auf der SD-Karte unter ESP32-OS\quake\pak0.pak.
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Wlan           # mit Testnetz (W0)
#     Liest SSID=… und PASSWORT=… aus wlan.local im Repo-Wurzelordner (in
#     .gitignore). Die Werte gehen nur als Build-Variablen in die Firmware,
#     dieses Skript gibt sie nie aus.
#   powershell -File esp32\firmware\bauen_flashen.ps1 -ChipRevision rev3_x
#     ESP32-P4 mit Chip-Revision v3.x (nur die beiden Waveshare-Boards). Die
#     Revision zeigt `espflash board-info`; Standard ist rev1_3 für v1.x.
#   powershell -File esp32\firmware\bauen_flashen.ps1 -Release -NurBauen  # Release-Firmware (O8)
#     Release-Firmware darf NIE WLAN-Zugangsdaten enthalten. -Release prüft das
#     dreifach und bricht sonst ab:
#     1. -Release zusammen mit -Wlan wird abgelehnt.
#     2. Ist vor dem Start irgendeine Umgebungsvariable ESP32OS_WLAN_* gesetzt
#        (Sitzung, Benutzer oder System), bricht das Skript ab, statt sie still
#        zu entfernen – die Firmware liest SSID/PASSWORT per option_env! beim
#        Übersetzen, ESP32OS_WLAN_VERGESSEN gehört auch nicht in ein Release.
#     3. Nach dem Bau wird jedes erzeugte Abbild (.elf und .bin) Byte für Byte
#        nach SSID und Passwort aus wlan.local durchsucht (falls die Datei
#        existiert); ein Treffer löscht die Abbilder und bricht ab. Ausgegeben
#        werden nie die Werte, nur das Ergebnis.
#     Cargo baut neu, wenn sich eine per option_env! gelesene Variable ändert;
#     Punkt 3 fängt trotzdem jeden Rest aus einem früheren -Wlan-Bau ab.
#
# Windows-Besonderheiten (alle hier erledigt):
# * esp-idf-sys verlangt kurze Pfade (Ausgabeordner ≤ 88 Zeichen) → Build-Ordner C:\eo.
# * Liegt der Build-Ordner ausserhalb des Projekts, findet esp-idf-sys die
#   Einstellungen in Cargo.toml nur über CARGO_WORKSPACE_DIR.
# * Ein "%" im Projektpfad bricht Batchdateien von ESP-IDF → das Projekt
#   wird über ein virtuelles Laufwerk (subst O:) angesprochen.
# * Komponenten aus der Registry (esp_hosted) haben sehr lange Pfade →
#   Zwischenspeicher C:\ec (IDF_COMPONENT_CACHE_PATH), esp_hosted selbst als
#   gekürzte Kopie unter C:\ec (werkzeuge\komponenten_holen.py).
# * bindgen braucht libclang (winget install LLVM.LLVM).
# Werkzeuge: rustup (Toolchain aus rust-toolchain.toml), cargo install ldproxy
# espflash --locked, LLVM, Python 3 mit Pillow und Git für Windows (sein Perl
# brauchen die Quellen des Browsers). Einzeln steht es in der README im
# Abschnitt „Building“.
[CmdletBinding()]
param(
    [ValidateSet('pudding-p4', 'hwtest', 'panelmess')][string]$Bin = 'pudding-p4',
    # Board (PR #3): waveshare (ESP32-P4-WIFI6-Touch-LCD-5, 32 MB) oder
    # guition (JC4880P443C_I_W, 16 MB, USB-Serial/JTAG) oder
    # waveshare-lcd-x (10.1 Zoll, experimentell, 32 MB)
    [ValidateSet('waveshare', 'guition', 'waveshare-lcd-x')][string]$Board = 'waveshare',
    [string]$Port = 'COM3',
    [ValidateSet('alle', 'esp32os', 'factory', 'doomapp', 'quakeapp')][string]$Nur = 'alle',
    [switch]$NurBauen,
    [string]$Daten = '',
    [switch]$Wlan,
    # Gemeinsame HATi-Unterstuetzung fuer experimentelle LCD-X-Eapps.
    [switch]$HatiPreview,
    # Native Apps: PSRAM-Heap ausfuehrbar, interner RAM bleibt geschuetzt.
    [switch]$NativeApps,
    # Native Apps ohne feste Prozess-Heap-Quote; gemeinsamer PSRAM-Heap.
    [switch]$NativeGlobalHeap,
    # Experimentelle feste LCD-X-Bildspeicher am Ende des PSRAM; nur bauen.
    [switch]$FixedFramebuffers,
    # Experimentelle 12-MiB-Datenpartition: ausschließlich bauen, nie flashen.
    [switch]$HatiLayout12M,
    # Experimenteller HATi-eapp-Modus: nur bauen, niemals automatisch flashen.
    [switch]$HatiEapps,
    # Native HATi-eapps behalten, aber Boot-Autostart im Build deaktivieren.
    [switch]$HatiEappsNoAutostart,
    # Unverifizierter HTTPS-Transport für HATi Admin; nur mit HatiEapps.
    [switch]$HatiEappHttps,
    # Unverifizierter asynchroner WebSocket-Transport; nur mit HatiEapps.
    [switch]$HatiEappWebSocket,
    # Unverifizierter HTTP-Streaming-Client; nur mit HatiEapps.
    [switch]$HatiEappStreamHttp,
    # Optional process-heap diagnostics for HATi Services.
    [switch]$HatiMemoryStats,
    [string]$BuildDirectory = '',
    [string]$ComponentCachePath = 'C:\ec',
    # Release-Firmware: ohne WLAN-Zugangsdaten, mit Prüfung (siehe Kopf)
    [switch]$Release,
    # Board nach dem Aufspielen nicht starten (erster Start erst beim
    # Mitschnitt, z. B. bildschirmfoto.py --reset)
    [switch]$Anhalten,
    [int]$Monitor = 0,
    # Chip-Revision des ESP32-P4: v1.x oder v3.x (sdkconfig.defaults.rev…)
    [ValidateSet('rev1_3', 'rev3_x')][string]$ChipRevision = 'rev1_3'
)
$danach = @()
if ($Anhalten) { $danach = @('--after', 'no-reset') }
$ErrorActionPreference = 'Stop'
foreach ($removed in @('ESP32OS_NATIVE_LCD_X', 'ESP32OS_DIRECT_LCD_X', 'ESP32OS_BUFFERLOS_LCD_X',
    'ESP32OS_HATI_SINGLE_FRAME', 'ESP32OS_ATOMIC_FRAMEBUFFERS', 'ESP32OS_BUFFERLOS_TRACE')) {
    if (Test-Path "Env:$removed") {
        throw "$removed has been removed; unset it and use LVGL_NATIVE_DIRECT=1 for native LVGL scanout"
    }
}
if ($env:LVGL_NATIVE_DIRECT -and $env:LVGL_NATIVE_DIRECT -notin @('0', '1')) {
    throw 'LVGL_NATIVE_DIRECT must be 0, 1, or unset'
}
if ($env:LVGL_NATIVE_DIRECT -eq '1' -and
    ($Board -ne 'waveshare-lcd-x' -or $Bin -ne 'pudding-p4' -or $Nur -notin @('esp32os', 'factory') -or
     -not $NurBauen -or -not $NativeApps -or -not $HatiEapps -or
     $Release)) {
    throw 'LVGL_NATIVE_DIRECT requires a build-only native HATi LCD-X OS with two buffers'
}
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if ($ChipRevision -eq 'rev3_x' -and $Board -eq 'guition') { throw 'ChipRevision rev3_x gibt es nur für waveshare und waveshare-lcd-x' }

if ((Test-Path Env:ESP32OS_FRAME_COPY_BENCH) -and
    ($Board -ne 'waveshare-lcd-x' -or $Bin -ne 'pudding-p4' -or
     $Nur -notin @('esp32os', 'factory') -or -not $NurBauen -or $Release)) {
    throw 'ESP32OS_FRAME_COPY_BENCH requires a two-framebuffer LCD-X OS build with -NurBauen and without -Release'
}

if (Test-Path Env:ESP32OS_FIXED_FRAMEBUFFER) {
    throw 'Set -FixedFramebuffers instead of ESP32OS_FIXED_FRAMEBUFFER'
}
if ($FixedFramebuffers -and ($Board -ne 'waveshare-lcd-x' -or $Bin -ne 'pudding-p4' -or $Nur -notin @('esp32os', 'factory') -or -not $NurBauen -or $Release)) {
    throw 'FixedFramebuffers requires LCD-X, -Nur esp32os and -NurBauen without -Release'
}
if ($NativeApps -and ($Bin -ne 'pudding-p4' -or $Nur -notin @('esp32os', 'factory'))) {
    throw 'NativeApps requires -Nur esp32os (or factory)'
}
if ($NativeGlobalHeap -and -not $NativeApps) {
    throw 'NativeGlobalHeap requires -NativeApps'
}
if ($HatiPreview -and ($Board -ne 'waveshare-lcd-x' -or $Bin -ne 'pudding-p4' -or $Release -or $Nur -notin @('alle', 'esp32os', 'factory'))) {
    throw 'HatiPreview requires an LCD-X OS build without -Release'
}
if ($HatiLayout12M -and (-not $HatiPreview -or -not $NurBauen -or $Daten -or $Monitor -or $Anhalten)) {
    throw 'HatiLayout12M requires -HatiPreview and -NurBauen; flashing, data upload and monitoring are disabled'
}
if ($HatiEapps -and (-not $HatiPreview -or -not $HatiLayout12M -or -not $NativeApps -or -not $NurBauen)) {
    throw 'HatiEapps requires -HatiPreview -HatiLayout12M -NativeApps and -NurBauen'
}
if ($HatiEappsNoAutostart -and -not $HatiEapps) {
    throw 'HatiEappsNoAutostart requires -HatiEapps'
}
if ($HatiEappHttps -and -not $HatiEapps) {
    throw 'HatiEappHttps requires -HatiEapps'
}
if ($HatiEappWebSocket -and -not $HatiEapps) {
    throw 'HatiEappWebSocket requires -HatiEapps'
}
if ($HatiEappStreamHttp -and -not $HatiEapps) {
    throw 'HatiEappStreamHttp requires -HatiEapps'
}
if ($HatiMemoryStats -and -not $HatiEapps) {
    throw 'HatiMemoryStats requires -HatiEapps'
}
if ($ChipRevision -eq 'rev3_x' -and $Board -ne 'waveshare-lcd-x') {
    throw 'ChipRevision rev3_x is supported by this script only for waveshare-lcd-x'
}

# Release (O8): nie mit WLAN-Zugangsdaten (Prüfungen 1 und 2, siehe Kopf)
if ($Release) {
    if ($Wlan) { throw 'Release: -Wlan ist verboten (Release-Firmware ohne WLAN-Zugangsdaten)' }
    $gesetzt = @()
    foreach ($ziel in 'Process', 'User', 'Machine') {
        $alle = [Environment]::GetEnvironmentVariables($ziel)
        foreach ($k in $alle.Keys) {
            # WLAN-Zugangsdaten und alle Entwicklungs-Schalter (Autopilot,
            # Testordner, Spiel-Tippen, Selbsttests, Fotos …) – sie wirken
            # zur Übersetzungszeit und gehören nie in ein Release
            if ($k -like 'ESP32OS_*' -or $k -like 'KERN_*TEST' -or $k -like 'DOOM_*' -or $k -in 'KONSOLE_AUTOPILOT', 'KONSOLE_BILDER', 'KONSOLE_RUNDGANG', 'KONSOLE_START', 'KONSOLE_WEICH') { $gesetzt += "$k ($ziel)" }
        }
    }
    if ($gesetzt.Count -gt 0) {
        throw ('Release: WLAN- bzw. Entwicklungs-Variablen gesetzt, bitte entfernen: ' + ($gesetzt -join ', '))
    }
}
# Prüfung 3: Abbild enthält weder SSID noch Passwort aus wlan.local. Gibt nur
# das Ergebnis aus, nie die Werte.
function Test-ReleaseAbbild([string]$pfad) {
    # Spieldaten (DOOM1.WAD, pak0.pak) nie im Release (S5, Auftrag 12.8)
    python -I (Join-Path $repo 'esp32\werkzeuge\spieldaten_pruefen.py') $pfad
    if ($LASTEXITCODE -ne 0) { throw "Release: Spieldaten im Abbild $(Split-Path -Leaf $pfad) - Abbild verworfen" }
    $datei = Join-Path $repo 'wlan.local'
    if (-not (Test-Path $datei)) {
        Write-Host "Release-Pruefung $(Split-Path -Leaf $pfad): keine wlan.local, Byte-Suche entfaellt"
        return
    }
    $latin1 = [Text.Encoding]::GetEncoding(28591)
    $inhalt = $latin1.GetString([IO.File]::ReadAllBytes($pfad))
    foreach ($z in Get-Content -Encoding UTF8 $datei) {
        if ($z -match '^\s*(SSID|PASSWORT)\s*=\s*(.+?)\s*$') {
            $art = $Matches[1]
            $wert = $latin1.GetString([Text.Encoding]::UTF8.GetBytes($Matches[2]))
            $Matches = $null
            if ($inhalt.IndexOf($wert, [StringComparison]::Ordinal) -ge 0) {
                $wert = $null
                throw "Release: $art aus wlan.local steht im Abbild $(Split-Path -Leaf $pfad) - Abbild verworfen"
            }
            $wert = $null
        }
    }
    Write-Host "Release-Pruefung $(Split-Path -Leaf $pfad): keine WLAN-Zugangsdaten"
}
# Veröffentlichte Abbilder (.bin) ohne lokale Pfade: weder das Benutzerverzeichnis
# noch der Benutzername dürfen darin stehen (Rust-Panikmeldungen, C-Asserts).
function Test-ReleasePfade([string]$pfad) {
    $latin1 = [Text.Encoding]::GetEncoding(28591)
    $inhalt = $latin1.GetString([IO.File]::ReadAllBytes($pfad))
    $heim = $env:USERPROFILE
    # Pfade ohne Rücksicht auf Gross/klein; der Name allein genau (klein
    # geschrieben steckt er leicht in gewöhnlichen Wörtern, z. B. „framerate“)
    $pruefen = @(
        @($heim, [StringComparison]::OrdinalIgnoreCase),
        @($heim.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase),
        @((Split-Path -Leaf $heim), [StringComparison]::Ordinal)
    )
    foreach ($p in $pruefen) {
        if ($p[0] -and $inhalt.IndexOf($p[0], $p[1]) -ge 0) {
            throw "Release: lokaler Pfad/Benutzername im Abbild $(Split-Path -Leaf $pfad) - Abbild verworfen"
        }
    }
    Write-Host "Release-Pruefung $(Split-Path -Leaf $pfad): keine lokalen Pfade"
}
$isoliert = $Board -eq 'waveshare-lcd-x'
if ($BuildDirectory -and -not $isoliert) { throw 'BuildDirectory is supported only for isolated LCD-X builds' }
$bauRepo = if ($isoliert) { $repo } else { 'O:' }
# LCD-X-Bauten teilen weder ein Laufwerk noch erzeugte Dateien mit anderen Checkouts.
if (-not $isoliert -or $repo.Contains('%') -or $repo.Contains("'")) {
    $o_ziel = (subst | Where-Object { $_ -like 'O:\: => *' } | Select-Object -First 1)
    if ($o_ziel) {
        $o_pfad = ($o_ziel -replace '^O:\\: => ', '').TrimEnd('\')
        if ((Resolve-Path $o_pfad).Path -ne (Resolve-Path $repo).Path) {
            throw "Laufwerk O: zeigt auf '$o_pfad', nicht auf diesen Checkout '$repo'"
        }
    } elseif (Test-Path 'O:\') {
        throw 'Laufwerk O: ist belegt (kein subst)'
    } else {
        subst O: $repo
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the build drive' }
    }
    $bauRepo = 'O:'
}
$bauFirmware = "$bauRepo\esp32\firmware"

$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
    [Environment]::GetEnvironmentVariable('Path', 'User') + ';C:\Program Files\LLVM\bin'
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
# Bauprofil nur aus Cargo.toml: Stehen in der Umgebung noch die Werte für
# schnelle Zwischenbauten der Tests (opt-level 1), entstünde still eine
# Firmware, deren Bildausgabe 2,5-mal so lange braucht (22.12.).
Get-ChildItem Env: | Where-Object { $_.Name -like 'CARGO_PROFILE_*' -or $_.Name -eq 'RUSTFLAGS' } | ForEach-Object {
    Write-Warning "$($_.Name)=$($_.Value) gilt für die Firmware nicht"
    Remove-Item "Env:$($_.Name)"
}
# Jedes Board baut in einen eigenen Ordner (nie das Abbild des anderen)
$eo = if ($HatiLayout12M -and $ChipRevision -eq 'rev3_x') { 'C:\eh12_v3' } elseif ($HatiLayout12M) { 'C:\eh12' } elseif ($Board -eq 'guition') { 'C:\eo_guition' } elseif ($Board -eq 'waveshare-lcd-x' -and $ChipRevision -eq 'rev3_x') { 'C:\eo_lcd_x_v3' } elseif ($Board -eq 'waveshare-lcd-x') { 'C:\eo_lcd_x' } else { 'C:\eo' }
if (-not $HatiLayout12M -and $Board -eq 'waveshare' -and $ChipRevision -eq 'rev3_x') { $eo += '3' }
$eoBasis = $eo
# Kurzer, separater Build-Pfad: keine gemischten SDK-Konfigurationen.
if ($NativeApps) { $eo += 'n' }
if ($HatiEapps) { $eo += 'e' }
if ($HatiEappsNoAutostart) { $eo += 'd' }
if ($HatiEappHttps) { $eo += 'h' }
if ($HatiEappWebSocket) { $eo += 'w' }
if ($HatiEappStreamHttp) { $eo += 's' }
if ($HatiMemoryStats) { $eo += 'm' }
if ($NativeGlobalHeap) { $eo += 'g' }
if ($FixedFramebuffers) { $eo += 'f' }
# ESP-IDF erlaubt unter Windows maximal zehn Zeichen im Build-Ordnernamen.
if ((Split-Path $eo -Leaf).Length -gt 10) {
    $kurzBoard = if ($HatiLayout12M) { 'h' } elseif ($Board -eq 'guition') { 'g' } elseif ($Board -eq 'waveshare-lcd-x') { 'x' } else { 'w' }
    $kurzRevision = if ($ChipRevision -eq 'rev3_x') { '3' } else { '1' }
    $eo = "C:\$kurzBoard$kurzRevision$($eo.Substring($eoBasis.Length))"
}
if ($isoliert) {
    if ($BuildDirectory) {
        $requestedBuild = [IO.Path]::GetFullPath($BuildDirectory)
        if ([IO.Path]::GetDirectoryName($requestedBuild) -ne 'C:\' -or
            (Split-Path -Leaf $requestedBuild).Length -gt 10) {
            throw 'BuildDirectory must be a direct child of C:\ with a name of at most 10 characters'
        }
        $eo = $requestedBuild
    } else {
        $cacheKey = [Text.Encoding]::UTF8.GetBytes("$($repo.ToLowerInvariant())|$eo")
        $cacheHash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($cacheKey)).Replace('-', '').Substring(0, 8).ToLowerInvariant()
        $eo = "C:\e$cacheHash"
    }
    Write-Host "Isolated LCD-X build: $eo"
}
$groesse = if ($Board -eq 'guition') { '16mb' } else { '32mb' }
$chip_args = if ($ChipRevision -eq 'rev3_x') { @('--min-chip-rev', '3.0') } else { @() }
$tabelle = if ($HatiLayout12M) { 'partitions_lcd_x_hati_12m.csv' } elseif ($Board -eq 'guition') { 'partitions_guition.csv' } else { 'partitions.csv' }
if ($Board -eq 'guition') {
    $env:ESP_IDF_SDKCONFIG_DEFAULTS = 'sdkconfig.defaults;sdkconfig.defaults.rev1_3;sdkconfig.defaults.guition'
} elseif ($Board -eq 'waveshare-lcd-x') {
    $env:ESP_IDF_SDKCONFIG_DEFAULTS = "$bauFirmware\sdkconfig.defaults;$bauFirmware\sdkconfig.defaults.$ChipRevision;$bauFirmware\sdkconfig.defaults.lcd-x"
} elseif ($ChipRevision -eq 'rev3_x') {
    $env:ESP_IDF_SDKCONFIG_DEFAULTS = 'sdkconfig.defaults;sdkconfig.defaults.rev3_x'
} else {
    Remove-Item Env:ESP_IDF_SDKCONFIG_DEFAULTS -ErrorAction SilentlyContinue
}
if ($HatiPreview) {
    $env:ESP_IDF_SDKCONFIG_DEFAULTS += ";$bauFirmware\sdkconfig.defaults.hati"
}
if ($HatiLayout12M) {
    $env:ESP_IDF_SDKCONFIG_DEFAULTS += ";$bauFirmware\sdkconfig.defaults.hati_12m"
}
if ($NativeApps) {
    if (-not $env:ESP_IDF_SDKCONFIG_DEFAULTS) {
        $env:ESP_IDF_SDKCONFIG_DEFAULTS = "$bauFirmware\sdkconfig.defaults;$bauFirmware\sdkconfig.defaults.rev1_3"
    }
    $env:ESP_IDF_SDKCONFIG_DEFAULTS += ";$bauFirmware\sdkconfig.defaults.native_apps"
    Write-Warning 'NativeApps enables execution from PSRAM heap; run trusted apps only'
}
if ($Board -eq 'waveshare-lcd-x') {
    $env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE = "$bauFirmware\extra_components_lcd_x.toml"
    if ($FixedFramebuffers) {
        $env:IDF_PATH = Join-Path $env:USERPROFILE '.espressif\esp-idf\v5.5.5'
        $fbOverrides = "$eo\fixed"
        python (Join-Path $PSScriptRoot 'werkzeuge\fixed_lcd_x_idf.py') $env:IDF_PATH $fbOverrides
        if ($LASTEXITCODE -ne 0) { throw 'Fixed framebuffer ESP-IDF override preparation failed' }
        $env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE = "$bauFirmware\extra_components_lcd_x_fixed_fb.toml"
        $env:ESP32OS_FIXED_FRAMEBUFFER = '1'
        $env:ESP32OS_PSRAM_ADDRESSES = '1'
    }
} else {
    Remove-Item Env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE -ErrorAction SilentlyContinue
}
if ($isoliert) {
    New-Item -ItemType Directory -Force $eo | Out-Null
    $components = (Get-Content -Raw $env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE).Replace('O:', $bauRepo)
    if ($FixedFramebuffers) {
        $components = $components.Replace('C:\p4fxc', $fbOverrides)
    }
    $env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE = "$eo\extra-components.toml"
    if (-not (Test-Path $env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE) -or
        [IO.File]::ReadAllText($env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE) -ne $components) {
        [IO.File]::WriteAllText($env:ESP_IDF_SYS_EXTRA_COMPONENTS_FILE, $components)
    }
}
$env:CARGO_TARGET_DIR = $eo
if ($Board -eq 'waveshare-lcd-x') {
    # esp-idf-sys writes its dependency lock in PROJECT_DIR (= workspace).
    # Keep the LCD-X lock separate from other boards, profiles and revisions.
    $env:CARGO_WORKSPACE_DIR = "$eo\project"
    New-Item -ItemType Directory -Force $env:CARGO_WORKSPACE_DIR | Out-Null
    # immer dieselben Fassungen der Komponenten
    $sperre = "$env:CARGO_WORKSPACE_DIR\components_esp32p4.lock"
    $soll = "$bauFirmware\components_lcd_x.lock"
    # (nur bei anderem Inhalt: eine neue Datei liesse ESP-IDF ganz neu bauen)
    $inhalt = { param($p) if (Test-Path $p) { (Get-Content -Raw $p) -replace "`r", '' } }
    if ((& $inhalt $sperre) -ne (& $inhalt $soll)) { Copy-Item $soll $sperre -Force }
} else {
    $env:CARGO_WORKSPACE_DIR = $bauFirmware
}
# Zwischenspeicher des Komponenten-Managers mit kurzem Pfad: esp_hosted
# enthält Beispiele mit sehr tiefen Ordnern (Windows-Grenze 260 Zeichen).
$componentCachePath = [IO.Path]::GetFullPath($ComponentCachePath)
if ($ComponentCachePath -ne 'C:\ec' -and
    $componentCachePath.Length -gt 10) {
    throw 'A custom ComponentCachePath must have at most 10 characters'
}
$env:ESP32OS_EC = $componentCachePath
$env:IDF_COMPONENT_CACHE_PATH = $componentCachePath
# Testnetz (W0): nur aus der lokalen Datei wlan.local, nie ausgeben
Remove-Item Env:ESP32OS_WLAN_SSID, Env:ESP32OS_WLAN_PASSWORT -ErrorAction SilentlyContinue
if ($Wlan) {
    $datei = Join-Path $repo 'wlan.local'
    if (-not (Test-Path $datei)) { throw 'wlan.local fehlt (Repo-Wurzel, Zeilen SSID=... und PASSWORT=...)' }
    foreach ($z in Get-Content -Encoding UTF8 $datei) {
        if ($z -match '^\s*SSID\s*=\s*(.+?)\s*$') { $env:ESP32OS_WLAN_SSID = $Matches[1] }
        if ($z -match '^\s*PASSWORT\s*=\s*(.+?)\s*$') { $env:ESP32OS_WLAN_PASSWORT = $Matches[1] }
    }
    $Matches = $null
    if (-not $env:ESP32OS_WLAN_SSID -or -not $env:ESP32OS_WLAN_PASSWORT) { throw 'wlan.local: SSID oder PASSWORT fehlt' }
}

# H4: Gerätepunkte je logischem Punkt, in Vierteln (kern::mass). Nur diese
# Fassung der Symbole kommt ins Abbild.
$env:ESP32OS_MASS = if ($Board -eq 'guition') { '5' } else { '8' }

# Programm → Cargo-Merkmal, Adresse und Name der App-Partition.
$programme = @(
    @{ Name = 'esp32os';  Merkmal = '';      Platz = 'esp32os_a'; Adresse = '0x20000' },
    @{ Name = 'doomapp';  Merkmal = 'doom';  Platz = 'doomapp';   Adresse = $(if ($Board -eq 'guition') { '0xBC0000' } else { '0xC00000' }) },
    @{ Name = 'quakeapp'; Merkmal = 'quake'; Platz = 'quakeapp';  Adresse = $(if ($Board -eq 'guition') { '0xD80000' } else { '0xE00000' }) }
)
if ($Board -eq 'guition') {
    foreach ($p in $programme) { $p.Merkmal = (@('guition') + @($p.Merkmal | Where-Object { $_ })) -join ',' }
} elseif ($Board -eq 'waveshare-lcd-x') {
    foreach ($p in $programme) { $p.Merkmal = (@('waveshare-lcd-x') + @($p.Merkmal | Where-Object { $_ })) -join ',' }
}
if ($HatiPreview) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',hati' }
}
if ($NativeGlobalHeap) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',native-global-heap' }
}
if ($HatiMemoryStats) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',hati-memory-stats' }
}
if ($HatiLayout12M) {
    foreach ($p in $programme) { $p.Merkmal += ',experimental-hati-layout-12m' }
}
if ($HatiEapps) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',experimental-hati-eapps' }
}
if ($HatiEappsNoAutostart) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',experimental-hati-eapps-no-autostart' }
}
if ($HatiEappHttps) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',experimental-hati-eapp-https' }
}
if ($HatiEappWebSocket) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',experimental-hati-eapp-websocket' }
}
if ($HatiEappStreamHttp) {
    foreach ($p in $programme | Where-Object { $_.Name -eq 'esp32os' }) { $p.Merkmal += ',experimental-hati-eapp-stream-http' }
}
if ($Nur -eq 'factory') { $Nur = 'esp32os' }
if ($Bin -ne 'pudding-p4') { $programme = @($programme[0]) }
elseif ($Nur -ne 'alle') { $programme = @($programme | Where-Object { $_.Name -eq $Nur }) }

$oldNsSource = $env:NETSURF_QUELLEN
Push-Location $bauFirmware
try {
    # Gekürzte lokale Kopien von Registry-Komponenten (esp_hosted, siehe
    # komponenten\esp32os\idf_component.yml): feste Version, SHA-256 geprüft.
    python werkzeuge\komponenten_holen.py
    if ($LASTEXITCODE -ne 0) { throw 'Komponenten holen fehlgeschlagen' }
    if (-not $env:NETSURF_QUELLEN) {
        python ..\netsurf\werkzeuge\quellen_holen.py
        if ($LASTEXITCODE -ne 0) { throw 'Quellen des Browsers holen fehlgeschlagen' }
    }
    if ($isoliert) {
        $nsSource = if ($env:NETSURF_QUELLEN) { $env:NETSURF_QUELLEN } else { 'C:\ns\3.11' }
        python werkzeuge\isolated_netsurf.py $nsSource "$eo\ns"
        if ($LASTEXITCODE -ne 0) { throw 'Isolated NetSurf preparation failed' }
        $env:NETSURF_QUELLEN = "$eo\ns\3.11"
        $oldListOnly = $env:NETSURF_LIST_ONLY
        try {
            $env:NETSURF_LIST_ONLY = '1'
            cargo build --manifest-path "$bauRepo\esp32\Cargo.toml" -p netsurf --target x86_64-pc-windows-msvc --target-dir "$eo\nshost"
            if ($LASTEXITCODE -ne 0) { throw 'Isolated NetSurf source-list generation failed' }
        } finally {
            $env:NETSURF_LIST_ONLY = $oldListOnly
        }
    } else {
        $ns = if ($env:NETSURF_QUELLEN) { $env:NETSURF_QUELLEN } else { 'C:\ns\3.11' }
        $liste = "$ns\erzeugt\netsurf_quellen.cmake"
        $kiste = Get-ChildItem "$bauRepo\esp32\netsurf\build.rs", "$bauRepo\esp32\netsurf\c", "$bauRepo\esp32\netsurf\compat", "$bauRepo\esp32\netsurf\js" -File -Recurse | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not (Test-Path $liste) -or $kiste.LastWriteTime -gt (Get-Item $liste).LastWriteTime) {
            Remove-Item $liste -ErrorAction SilentlyContinue
            $oldListOnly = $env:NETSURF_LIST_ONLY
            Push-Location "$bauRepo\esp32\netsurf"
            try {
                $env:NETSURF_LIST_ONLY = '1'
                cargo check --release --target-dir "$eo\liste"
                if ($LASTEXITCODE -ne 0) { throw 'Liste der Browser-Quellen fehlgeschlagen' }
                if (-not (Test-Path $liste)) { throw "Liste der Browser-Quellen fehlt: $eo\liste loeschen und neu bauen" }
            } finally {
                $env:NETSURF_LIST_ONLY = $oldListOnly
                Pop-Location
            }
        }
    }
    # esp-idf-sys bemerkt Änderungen am C-Code der Komponenten (Doom, Quake)
    # nicht: dann sdkconfig.defaults anfassen – ESP-IDF baut neu (nur Geändertes).
    $stempel = "$eo\doom_c.stamp"
    New-Item -ItemType Directory -Force $eo | Out-Null
    # (auch die angepasste esp_hosted-Kopie unter C:\ec, siehe komponenten_holen.py)
    $neuste = Get-ChildItem "$bauRepo\esp32\doom\doomgeneric", "$bauRepo\esp32\quake\quakegeneric", "$bauFirmware\komponenten", "$bauRepo\esp32\kolibri\kolibri_c", "$bauRepo\esp32\kolibri\c", "$bauRepo\esp32\kolibri\include", "$bauRepo\esp32\netsurf\c", "$componentCachePath\v3.1.0" -File -Recurse | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not (Test-Path $stempel) -or $neuste.LastWriteTime -gt (Get-Item $stempel).LastWriteTime) {
        (Get-Item "$bauFirmware\sdkconfig.defaults").LastWriteTime = Get-Date
        New-Item -ItemType File -Force $stempel | Out-Null
    }
    $elf = "$eo\riscv32imafc-esp-espidf\release\$Bin"
    # Pfade im Benutzerverzeichnis (.rustup, .cargo, Repo) in Panikmeldungen
    # und Debug-Infos als ~ (C-Code: -ffile-prefix-map in den Komponenten)
    $pfadschutz = "target.riscv32imafc-esp-espidf.rustflags=['--remap-path-prefix=$($env:USERPROFILE)=~']"
    foreach ($p in $programme) {
        if ($p.Merkmal) {
            cargo build --release --bin $Bin --config $pfadschutz --features $p.Merkmal
        } else {
            cargo build --release --bin $Bin --config $pfadschutz
        }
        if ($LASTEXITCODE -ne 0) { throw "Build $($p.Name) fehlgeschlagen" }
        Copy-Item $elf "$eo\$($p.Name).elf" -Force
        espflash save-image --chip esp32p4 --flash-freq 80mhz --flash-size $groesse @chip_args --partition-table $tabelle --target-app-partition $p.Platz "$eo\$($p.Name).elf" "$eo\$($p.Name).bin"
        if ($LASTEXITCODE -ne 0) { throw "Abbild $($p.Name) fehlgeschlagen" }
        if ($HatiLayout12M) {
            $size = (Get-Item "$eo\$($p.Name).bin").Length
            $labels = if ($p.Name -eq 'esp32os') { @('esp32os_a', 'esp32os_b') } else { @($p.Name) }
            foreach ($label in $labels) {
                $entry = @(Get-Content $tabelle | Where-Object { $_ -match "^\s*$label\s*," })
                if ($entry.Count -ne 1) { throw "Partition $label fehlt oder ist mehrfach vorhanden" }
                $fields = $entry[0].Split(',')
                if ($fields.Count -lt 5) { throw "Ungültiger Partitionseintrag: $label" }
                $limit = [Convert]::ToInt64($fields[4].Trim().Substring(2), 16)
                if ($size -gt $limit) { throw "$($p.Name): $size bytes exceeds $label partition size $limit" }
                Write-Host "$($p.Name) / ${label}: $size / $limit bytes; $($limit - $size) bytes free"
            }
        }
        if ($Release) {
            try {
                Test-ReleaseAbbild "$eo\$($p.Name).elf"
                Test-ReleaseAbbild "$eo\$($p.Name).bin"
                Test-ReleasePfade "$eo\$($p.Name).bin"
            } catch {
                Remove-Item "$eo\$($p.Name).elf", "$eo\$($p.Name).bin" -Force -ErrorAction SilentlyContinue
                throw
            }
        }
    }
    if ($HatiLayout12M -or $NativeApps) {
        $sdkconfig = Get-ChildItem "$eo\riscv32imafc-esp-espidf\release\build\esp-idf-sys" -Filter sdkconfig -Recurse |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $sdkconfig) { throw 'ESP-IDF-Konfiguration nicht gefunden' }
        $settings = Get-Content $sdkconfig.FullName
    }
    if ($NativeApps) {
        foreach ($required in @('CONFIG_ESP_SYSTEM_PMP_IDRAM_SPLIT=y', '# CONFIG_SPIRAM_PRE_CONFIGURE_MEMORY_PROTECTION is not set')) {
            if ($settings -cnotcontains $required) { throw "NativeApps ESP-IDF-Konfiguration fehlt: $required" }
        }
    }
    if ($HatiLayout12M) {
        foreach ($required in @('CONFIG_IDF_EXPERIMENTAL_FEATURES=y', 'CONFIG_BOOTLOADER_CACHE_32BIT_ADDR_QUAD_FLASH=y', 'CONFIG_ESPTOOLPY_FLASHSIZE_32MB=y')) {
            if ($settings -cnotcontains $required) { throw "Experimentelle ESP-IDF-Konfiguration fehlt: $required" }
        }
        $boot = Get-ChildItem "$eo\riscv32imafc-esp-espidf\release\build\esp-idf-sys" -Filter bootloader.bin -Recurse |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $boot) { throw 'Experimenteller Bootloader nicht gefunden' }
        Copy-Item $boot.FullName "$eo\bootloader.bin" -Force
        espflash partition-table $tabelle --to-binary --output "$eo\partition-table.bin"
        if ($LASTEXITCODE -ne 0) { throw 'Experimentelle Partitionstabelle ungültig' }
        Write-Host "Experimental images and table: $eo (build only; do not flash)"
    }
    if ($NurBauen) { return }
    # Bootloader von ESP-IDF (mit Rollback, CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE)
    $boot = Get-ChildItem "$eo\riscv32imafc-esp-espidf\release\build\esp-idf-sys" -Filter bootloader.bin -Recurse | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    foreach ($p in $programme) {
        if ($p.Name -eq 'esp32os') {
            # Mit Bootloader und Partitionstabelle; otadata löschen → Start in esp32os_a.
            espflash flash --port $Port --baud 921600 --flash-freq 80mhz --flash-size $groesse @chip_args --bootloader $boot.FullName --partition-table $tabelle --target-app-partition esp32os_a --erase-parts otadata --non-interactive @danach "$eo\esp32os.elf"
        } else {
            espflash write-bin --port $Port --baud 921600 --non-interactive @danach $p.Adresse "$eo\$($p.Name).bin"
        }
        if ($LASTEXITCODE -ne 0) { throw "Aufspielen $($p.Name) fehlgeschlagen (Board an `"USB TO UART`"? Sonst BOOT halten + RESET)" }
    }
    if ($Daten) {
        # Partition „daten“ (FAT mit Verschleissausgleich, siehe partitions.csv).
        # Das Journal davor löschen: es gehört zum alten Inhalt (Z77)
        espflash erase-region --port $Port --baud 921600 --non-interactive --after no-reset 0x12000 0xE000
        if ($LASTEXITCODE -ne 0) { throw 'Journal löschen fehlgeschlagen' }
        espflash write-bin --port $Port --baud 921600 --non-interactive $(if ($Board -eq 'guition') { '0xF40000' } else { '0x1000000' }) $Daten
        if ($LASTEXITCODE -ne 0) { throw 'Daten-Abbild aufspielen fehlgeschlagen' }
    }
    if ($Monitor -gt 0) {
        $log = Join-Path $env:TEMP "esp32_$Bin.log"
        $p = Start-Process espflash -ArgumentList @('monitor', '--port', $Port, '--non-interactive') `
            -RedirectStandardOutput $log -PassThru -NoNewWindow
        if (-not $p.WaitForExit($Monitor * 1000)) { Stop-Process $p -Force }
        Get-Content $log
    }
} finally {
    if ($isoliert) { $env:NETSURF_QUELLEN = $oldNsSource }
    Pop-Location
}
