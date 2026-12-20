$ErrorActionPreference = 'Stop'
$targetDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\target\native-rust-apps'))
Push-Location $PSScriptRoot
try {
    cargo build --workspace --release --target riscv32imac-unknown-none-elf --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw 'Rust app build failed' }
    foreach ($name in @('rust-counter', 'hatidart', 'hati-desktop')) {
        $image = Join-Path $targetDir "$name.eapp"
        Copy-Item -LiteralPath (Join-Path $targetDir "riscv32imac-unknown-none-elf\release\$name") -Destination $image
        Write-Output "Rust app: $image"
    }
} finally {
    Pop-Location
}
