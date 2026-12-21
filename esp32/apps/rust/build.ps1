param([switch]$HatiCamera)

$ErrorActionPreference = 'Stop'
$targetDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\target\native-rust-apps'))
Push-Location $PSScriptRoot
try {
    $features = if ($HatiCamera) { @('--features', 'hati-services/experimental-gallery') } else { @() }
    cargo build --workspace --release --target riscv32imac-unknown-none-elf --target-dir $targetDir @features
    if ($LASTEXITCODE -ne 0) { throw 'Rust app build failed' }
    $apps = @('rust-counter', 'hatidart', 'hati-desktop', 'hati-camera')
    if ($HatiCamera) { $apps += 'hati-services' }
    foreach ($name in $apps) {
        $image = Join-Path $targetDir "$name.eapp"
        Copy-Item -LiteralPath (Join-Path $targetDir "riscv32imac-unknown-none-elf\release\$name") -Destination $image
        Write-Output "Rust app: $image"
    }
} finally {
    Pop-Location
}
