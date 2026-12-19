$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    & "$PSScriptRoot/setup.ps1"
    cargo build --locked --release
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    $dest = Join-Path $root 'dist/RLink'
    New-Item -ItemType Directory -Path "$dest/licenses" -Force | Out-Null
    Copy-Item -LiteralPath target/release/rlink.exe -Destination "$dest/RLink.exe" -Force
    Copy-Item -LiteralPath tools/rclone.exe,README.md -Destination $dest -Force
    Copy-Item licenses/*.txt -Destination "$dest/licenses" -Force
    Compress-Archive -LiteralPath "$dest/RLink.exe","$dest/rclone.exe","$dest/README.md","$dest/licenses" -DestinationPath dist/RLink-windows-x64.zip -Force
    Get-FileHash -LiteralPath dist/RLink-windows-x64.zip | Format-List
} finally {
    Pop-Location
}
