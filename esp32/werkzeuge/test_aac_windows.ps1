# AAC (ADTS) mit dem Dekoder von Windows (Media Foundation) nach WAV:
# test_aac_windows.ps1 <ein.aac> <aus.wav>; Rate und Kanaele wie im Strom.
param([string]$Ein, [string]$Aus)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Media.Transcoding.MediaTranscoder, Windows.Media, ContentType = WindowsRuntime]
[void][Windows.Media.MediaProperties.MediaEncodingProfile, Windows.Media, ContentType = WindowsRuntime]
$alle = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 }
$mitWert = $alle | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
$mitStand = $alle | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncActionWithProgress`1' } | Select-Object -First 1
function Wait-Ergebnis($o, $typ) { $a = $mitWert.MakeGenericMethod($typ).Invoke($null, @($o)); [void]$a.Wait(-1); $a.Result }
$d = [System.IO.File]::ReadAllBytes($Ein)
$raten = 96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000
$rate = $raten[($d[2] -shr 2) -band 15]
$kanaele = (($d[2] -band 1) -shl 2) -bor ($d[3] -shr 6)
$quelle = Wait-Ergebnis ([Windows.Storage.StorageFile]::GetFileFromPathAsync($Ein)) ([Windows.Storage.StorageFile])
$ordner = Wait-Ergebnis ([Windows.Storage.StorageFolder]::GetFolderFromPathAsync((Split-Path $Aus))) ([Windows.Storage.StorageFolder])
$ziel = Wait-Ergebnis ($ordner.CreateFileAsync((Split-Path $Aus -Leaf), [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) ([Windows.Storage.StorageFile])
$p = [Windows.Media.MediaProperties.MediaEncodingProfile]::CreateWav('High')
$p.Audio = [Windows.Media.MediaProperties.AudioEncodingProperties]::CreatePcm($rate, $kanaele, 16)
$t = New-Object Windows.Media.Transcoding.MediaTranscoder
$r = Wait-Ergebnis ($t.PrepareFileTranscodeAsync($quelle, $ziel, $p)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
if (-not $r.CanTranscode) { throw "geht nicht: $($r.FailureReason)" }
$a = $mitStand.MakeGenericMethod([double]).Invoke($null, @($r.TranscodeAsync())); [void]$a.Wait(-1)
