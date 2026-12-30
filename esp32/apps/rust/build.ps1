param([switch]$HatiCamera, [switch]$Lvgl, [switch]$HatiMemoryStats, [switch]$HatiDebugStatesSd)

$ErrorActionPreference = 'Stop'
$targetDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\target\native-rust-apps'))
Push-Location $PSScriptRoot
try {
    $servicesFeatures = 'hati-services/experimental-gallery,hati-services/memory-limit'
    if ($HatiMemoryStats) { $servicesFeatures += ',hati-services/memory-stats' }
    if ($HatiDebugStatesSd) { $servicesFeatures += ',hati-services/HATI_DEBUG_STATES_SD' }
    cargo build --workspace --release --target riscv32imac-unknown-none-elf --target-dir $targetDir --features $servicesFeatures
    if ($LASTEXITCODE -ne 0) { throw 'Rust app build failed' }
    $apps = @('rust-counter', 'fb-timings', 'hatidart', 'hati-services', 'hati-desktop', 'hati-gallery', 'hati-camera', 'hati-admin')
    $titles = @{
        'hatidart' = 'HATi Dart'
        'hati-desktop' = 'HATi Panel'
        'hati-gallery' = 'HATi Gallery'
        'hati-camera' = 'HATi Camera'
        'hati-admin' = 'HATi Admin'
    }
    $memory = @{
        'rust-counter' = 32
        'fb-timings' = 32
        'hatidart' = 32
        'hati-admin' = 256
        'hati-gallery' = 768
        'hati-camera' = 512
        'hati-services' = 256
        'hati-desktop' = 500
    }
    $stack = @{
        'rust-counter' = 32
        'fb-timings' = 32
        'hatidart' = 32
        'hati-services' = 64
        'hati-desktop' = 64
        'hati-gallery' = 64
        'hati-camera' = 64
    }
    $packer = Join-Path $PSScriptRoot '..\desktop_icon.py'
    $icon = Join-Path $PSScriptRoot '..\..\desktop\daten\hati-icon.png'
    foreach ($name in $apps) {
        $image = Join-Path $targetDir "$name.eapp"
        $inputImage = Join-Path $targetDir "riscv32imac-unknown-none-elf\release\$name"
        $temporary = "$image.new"
        $packageArgs = @($inputImage, '--output', $temporary)
        if ($titles.ContainsKey($name)) { $packageArgs += @('--name', $titles[$name], '--icon', $icon) }
        if ($memory.ContainsKey($name)) { $packageArgs += @('--heap-kb', $memory[$name]) }
        else { $packageArgs += @('--heap-kb', 64) }
        if ($stack.ContainsKey($name)) { $packageArgs += @('--stack-kb', $stack[$name]) }
        else { $packageArgs += @('--stack-kb', 32) }

        python $packer @packageArgs
        if ($LASTEXITCODE -ne 0) { throw "EApp packaging failed for $name" }
        Move-Item -LiteralPath $temporary -Destination $image -Force
        Write-Output "Rust app: $image"
        if ($name -eq 'hatidart') {
            $sharedImage = Join-Path $targetDir 'hatidart-lvgl.eapp'
            Copy-Item -LiteralPath $image -Destination $sharedImage -Force
            Write-Output "Shared LVGL Dart app: $sharedImage"
        }
    }
    if ($Lvgl) {
        cargo build --manifest-path (Join-Path $PSScriptRoot 'lvgl-service\Cargo.toml') --release --bin lvgl-service --target riscv32imac-unknown-none-elf --target-dir $targetDir
        if ($LASTEXITCODE -ne 0) { throw 'Shared LVGL service build failed' }
        $image = Join-Path $targetDir 'lvgl-service.eapp'
        $inputImage = Join-Path $targetDir 'riscv32imac-unknown-none-elf\release\lvgl-service'
        Copy-Item -LiteralPath $inputImage -Destination $image -Force
        Write-Output "Shared LVGL service: $image"

        cargo build --manifest-path (Join-Path $PSScriptRoot 'lvgl-remote\Cargo.toml') --release --example lvgl-demo --target riscv32imac-unknown-none-elf --target-dir $targetDir
        if ($LASTEXITCODE -ne 0) { throw 'Shared LVGL demo client build failed' }
        $image = Join-Path $targetDir 'lvgl-demo.eapp'
        $inputImage = Join-Path $targetDir 'riscv32imac-unknown-none-elf\release\examples\lvgl-demo'
        $temporary = "$image.new"
        python $packer $inputImage --name 'LVGL Shared-Service Demo' --icon $icon --output $temporary
        if ($LASTEXITCODE -ne 0) { throw 'Shared LVGL demo packaging failed' }
        Move-Item -LiteralPath $temporary -Destination $image -Force
        Write-Output "Shared LVGL demo client: $image"

    }
} finally {
    Pop-Location
}
