# Drives the release build through the fixture matrix in one isolated profile per clip and records
# what the picture, the subtitle chip and the host log say. Nothing touches the user's own Arke.
#
#   powershell -NoProfile -File run-matrix.ps1 -Exe <arke.exe> -Matrix <dir> -Out <dir>
param(
  [Parameter(Mandatory = $true)] [string] $Exe,
  [Parameter(Mandatory = $true)] [string] $Matrix,
  [Parameter(Mandatory = $true)] [string] $Out
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force $Out | Out-Null
$results = @()
foreach ($dir in Get-ChildItem -Directory $Matrix) {
  $media = Get-ChildItem -File $dir.FullName | Where-Object { $_.Extension -in '.mp4', '.mkv', '.webm', '.avi', '.mov', '.wmv', '.flv', '.m4v', '.mpg' } | Select-Object -First 1
  if ($null -eq $media) { continue }
  # Arke lists a folder by name: the video's place in that order says how many Downs select it.
  $names = @(Get-ChildItem -File $dir.FullName | Sort-Object -Property Name | ForEach-Object { $_.Name })
  $downs = [array]::IndexOf($names, $media.Name) + 1
  $caseOut = Join-Path $Out $dir.Name
  Write-Host "== $($dir.Name) / $($media.Name)"
  & (Join-Path $here 'drive-arke.ps1') -Exe $Exe -Folder $dir.FullName -Keys "down space" `
    -Out $caseOut -Shots 1 -ShotDelayMs 4500 -SelectDowns $downs 2>&1 | Select-String -Pattern 'shot|no window|error' | ForEach-Object { Write-Host $_ }
  $log = Join-Path $caseOut "video-host.log"
  $arke = Join-Path $caseOut 'arke.err.log'
  $vout = ''
  $stopped = ''
  if (Test-Path $log) {
    $vout = (Select-String -Path $log -Pattern 'vout negotiated' | Select-Object -Last 1).Line
  }
  if (Test-Path $arke) {
    $stopped = (Select-String -Path $arke -Pattern 'the video player stopped|did not start' | Select-Object -Last 1).Line
  }
  $shot = Join-Path $caseOut 'shot0.png'
  $mid = ''
  if (Test-Path $shot) {
    Add-Type -AssemblyName System.Drawing
    $bmp = [System.Drawing.Bitmap]::FromFile($shot)
    $p = $bmp.GetPixel([int]($bmp.Width / 2), [int]($bmp.Height / 2))
    $mid = ('#{0:X2}{1:X2}{2:X2}' -f $p.R, $p.G, $p.B)
    $bmp.Dispose()
  }
  $results += [pscustomobject]@{
    case = $dir.Name
    media = $media.Name
    vout = ($vout -replace '.*vout negotiated ', '')
    failed = if ($stopped) { ($stopped -replace '.*\] ', '') } else { '' }
    mid = $mid
  }
}
$results | Format-Table -AutoSize | Out-String -Width 220 | Tee-Object -FilePath (Join-Path $Out 'matrix.txt')
$results | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $Out 'matrix.json')
