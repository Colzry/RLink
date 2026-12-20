[CmdletBinding()]
param([string]$PortableDirectory = 'dist')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $version = (Get-Content -LiteralPath Cargo.toml | Select-String '^version = "([0-9.]+)"$').Matches[0].Groups[1].Value
    $stem = "dist\RLink-$version-x64"
    $msi = "$stem.msi"
    $exe = "$stem-setup.exe"
    New-Item -ItemType Directory -Path dist,target/package -Force | Out-Null
    cargo rustc --locked --release --bin rlink -- -C target-feature=+crt-static
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    cargo rustc --locked --release --features windows-installer --bin uninstall -- -C target-feature=+crt-static
    if ($LASTEXITCODE) { throw 'Uninstaller build failed' }
    Copy-Item -LiteralPath target/release/uninstall.exe -Destination target/package/Uninstall.exe -Force
    # Use -PortableDirectory dist/portable when the previous EXE is running.
    New-Item -ItemType Directory -Path $PortableDirectory -Force | Out-Null
    $app = Join-Path $PortableDirectory 'RLink.exe'
    Copy-Item -LiteralPath target/release/rlink.exe -Destination $app -Force
    if ((Get-Item -LiteralPath $app).VersionInfo.ProductVersion -ne $version) { throw 'Update assets/rlink.rc to match Cargo.toml.' }
    $notices = foreach ($file in (Get-Item LICENSE,licenses/*.txt)) {
        $file.Name
        [IO.File]::ReadAllText($file.FullName)
        ''
    }
    $notices | Set-Content -Encoding UTF8 target/package/LICENSES.txt
    # The SDK includes a native Windows entry point for .NET Framework 4.7.2.
    # Only the build machine needs these packages. Cache the verified archives.
    $toolVersion = '4.0.6'
    $tools = Join-Path $root "target\wix-$toolVersion"
    $packages = @{
        'wixtoolset.sdk' = '029C37C6490A810F61BCD375DD661ACE04C328640A9DADAEF1E7149BC14FF0F6'
        'wixtoolset.ui.wixext' = 'E92C4DDAC5D17F5360291AB856C676E19FD92AF14DAFFB5D5D4B8E1E9C716B47'
    }
    New-Item -ItemType Directory -Force -Path $tools | Out-Null
    foreach ($id in $packages.Keys) {
        $archive = Join-Path $tools "$id.zip"
        if (!(Test-Path -LiteralPath $archive)) {
            $url = "https://api.nuget.org/v3-flatcontainer/$id/$toolVersion/$id.$toolVersion.nupkg"
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $archive
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -ne $packages[$id]) {
            throw "Unexpected checksum for $archive"
        }
        $destination = Join-Path $tools $id
        if (!(Test-Path -LiteralPath "$destination\.complete")) {
            Expand-Archive -LiteralPath $archive -DestinationPath $destination -Force
            New-Item -ItemType File -Path "$destination\.complete" -Force | Out-Null
        }
    }
    $wix = Join-Path $tools 'wixtoolset.sdk\tools\net472\x64\wix.exe'
    $ui = Join-Path $tools 'wixtoolset.ui.wixext\wixext4\WixToolset.UI.wixext.dll'
    & $wix build installer/Product.wxs -arch x64 -ext $ui -culture en-US -pdbtype none -d "Version=$version" -d "App=$app" -out $msi
    if ($LASTEXITCODE) { throw 'MSI build failed' }
    $previousMsi = $env:RLINK_SETUP_MSI
    try {
        $env:RLINK_SETUP_MSI = (Resolve-Path -LiteralPath $msi).Path
        cargo rustc --locked --release --features windows-installer --bin setup -- --cfg embedded_msi -C target-feature=+crt-static
        if ($LASTEXITCODE) { throw 'EXE build failed' }
        Copy-Item -LiteralPath target/release/setup.exe -Destination $exe -Force
    } finally {
        $env:RLINK_SETUP_MSI = $previousMsi
    }
    Get-FileHash -LiteralPath $app,$msi,$exe | Format-List
} finally {
    Pop-Location
}
