[CmdletBinding()]
param([switch]$InstallWinFsp)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $root 'tools'
$target = Join-Path $tools 'rclone.exe'
$binHash = 'A85E45EA173C71FBA29698C784A2AF6173A3BAAFC522E67B409C3DE6C4AD80C7'
$zipHash = 'DD427474E0CDB8BF1461C742340C893F153EC7BEDE92E5C1C80659248EC1DFA8'
$release = 'rclone-v1.76.1-windows-amd64'

if (!(Test-Path -LiteralPath $target -PathType Leaf)) {
    New-Item -ItemType Directory -Path $tools -Force | Out-Null
    $temp = Join-Path $root ('target/engine-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temp -Force | Out-Null
    $zip = Join-Path $temp 'rclone.zip'
    Invoke-WebRequest -UseBasicParsing -Uri "https://downloads.rclone.org/v1.76.1/$release.zip" -OutFile $zip
    if ((Get-FileHash -LiteralPath $zip).Hash -ne $zipHash) { throw 'rclone archive checksum mismatch' }
    Expand-Archive -LiteralPath $zip -DestinationPath $temp
    $exe = Join-Path $temp "$release/rclone.exe"
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $binHash) { throw 'rclone executable checksum mismatch' }
    Copy-Item -LiteralPath $exe -Destination $target
}
if ((Get-FileHash -LiteralPath $target).Hash -ne $binHash) {
    throw 'Unexpected tools/rclone.exe. Move it aside before installing the pinned release.'
}
Write-Host 'rclone 1.76.1 (Windows x64) verified.'
if (!(Get-Service -Name 'WinFsp.Launcher' -ErrorAction SilentlyContinue)) {
    if ($InstallWinFsp) {
        winget install --id WinFsp.WinFsp --exact --source winget
        if ($LASTEXITCODE -ne 0) { throw 'WinFsp installation failed.' }
    } else {
        Write-Warning 'Mounting drives needs WinFsp. Re-run setup.ps1 -InstallWinFsp or visit https://winfsp.dev/rel/'
    }
}
