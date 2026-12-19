$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    npm install --prefix target/ftp-test --ignore-scripts --no-audit --no-fund ftp-srv@4.6.3
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the loopback FTP fixture.' }
    $fixture = Join-Path $root 'target\smb-fixture'
    New-Item -ItemType Directory -Force -Path $fixture | Out-Null
    Copy-Item -LiteralPath scripts/smb-test.go -Destination $fixture -Force
    if (!(Test-Path "$fixture/go.mod")) {
        go -C $fixture mod init rlink-smb-test
    }
    go -C $fixture mod edit -require=github.com/jfjallid/go-smb@v0.12.0
    go -C $fixture build -mod=mod -o (Join-Path $root 'target\go-smb2.exe') .
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the loopback SMB fixture.' }
    $skip = if ($env:RLINK_FFMPEG) { 'live_video_playback' } else { 'video_playback' }
    cargo test --locked --release --lib -- --include-ignored --skip $skip --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Mount tests failed.' }
} finally {
    Pop-Location
}
