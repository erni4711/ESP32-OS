param([switch]$HatiCamera, [switch]$Lvgl)

$ErrorActionPreference = 'Stop'
$targetDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\target\native-rust-apps'))
Push-Location $PSScriptRoot
try {
    cargo build --workspace --release --target riscv32imac-unknown-none-elf --target-dir $targetDir --features hati-services/experimental-gallery
    if ($LASTEXITCODE -ne 0) { throw 'Rust app build failed' }
    $apps = @('rust-counter', 'fb-timings', 'hatidart', 'hati-services', 'hati-desktop', 'hati-gallery', 'hati-camera', 'hati-admin')
    $titles = @{
        'hatidart' = 'HATi Dart'
        'hati-desktop' = 'HATi Panel'
        'hati-gallery' = 'HATi Gallery'
        'hati-camera' = 'HATi Camera'
        'hati-admin' = 'HATi Admin'
    }
    # Conservative profiles for small clients; retain the existing stack default.
    $memory = @{
        'rust-counter' = 64
        'fb-timings' = 64
        'hatidart' = 128
    }
    $packer = Join-Path $PSScriptRoot '..\desktop_icon.py'
    $icon = Join-Path $PSScriptRoot '..\..\desktop\daten\hati-icon.png'
    foreach ($name in $apps) {
        $image = Join-Path $targetDir "$name.eapp"
        $inputImage = Join-Path $targetDir "riscv32imac-unknown-none-elf\release\$name"
        if ($titles.ContainsKey($name) -or $memory.ContainsKey($name)) {
            $temporary = "$image.new"
            $packageArgs = @($inputImage, '--output', $temporary)
            if ($titles.ContainsKey($name)) { $packageArgs += @('--name', $titles[$name], '--icon', $icon) }
            if ($memory.ContainsKey($name)) { $packageArgs += @('--heap-kb', $memory[$name], '--stack-kb', 64) }
            python $packer @packageArgs
            if ($LASTEXITCODE -ne 0) { throw "EApp packaging failed for $name" }
            Move-Item -LiteralPath $temporary -Destination $image -Force
        } else {
            Copy-Item -LiteralPath $inputImage -Destination $image -Force
        }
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
        $temporary = "$image.new"
        python $packer $inputImage --name 'Shared LVGL Service' --icon $icon --output $temporary
        if ($LASTEXITCODE -ne 0) { throw 'Shared LVGL service packaging failed' }
        Move-Item -LiteralPath $temporary -Destination $image -Force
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
