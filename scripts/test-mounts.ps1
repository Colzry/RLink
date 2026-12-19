$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
$oldBin = $env:GOBIN
try {
    & "$PSScriptRoot/setup.ps1"
    if (!(Test-Path -LiteralPath target/go-smb2.exe)) {
        $env:GOBIN = Join-Path $root 'target'
        go install github.com/macos-fuse-t/go-smb2@v0.0.0-20260921092600-277a93004112
        if ($LASTEXITCODE -ne 0) { throw 'Could not build the loopback SMB fixture.' }
    }
    cargo test --locked --lib -- --include-ignored --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Mount tests failed.' }
} finally {
    $env:GOBIN = $oldBin
    Pop-Location
}
