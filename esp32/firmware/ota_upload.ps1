# Push a prebuilt OS image, taking secrets from $SecretsFile.
param(
    [Parameter(Mandatory)][string]$Device,
    [Parameter(Mandatory)][string]$File,
    [string]$SecretsFile = (Join-Path $HOME 'secrets.yaml')
)
$ErrorActionPreference = 'Stop'

$image = (Resolve-Path -LiteralPath $File).Path
if (-not (Test-Path -LiteralPath $SecretsFile -PathType Leaf)) {
    throw "Secrets file not found: $SecretsFile (options: $(Join-Path $PSScriptRoot 'secrets.yaml'))"
}
$source = (Resolve-Path -LiteralPath $SecretsFile).Path
Write-Host "Secrets: $source"

# ESPHome only searches next to the configuration and caches the resolved
# secrets there, so run from a temporary directory that is removed afterwards.
$temp = Join-Path ([IO.Path]::GetTempPath()) "esp32os-ota-$([Guid]::NewGuid())"
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'esphome-ota.yaml') -Destination $temp
    Set-Content -LiteralPath (Join-Path $temp 'secrets.yaml') -Value "<<: !include '$($source.Replace("'", "''"))'" -Encoding utf8
    python -m esphome upload (Join-Path $temp 'esphome-ota.yaml') --device $Device --file $image
    $status = $LASTEXITCODE
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
exit $status
