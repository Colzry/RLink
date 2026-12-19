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
    # WiX is only used on the build machine.
    $wix = Join-Path $root 'target\wix3'
    if (!(Test-Path "$wix\light.exe")) {
        $archive = 'target\wix3.zip'
        if (!(Test-Path $archive)) {
            Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $archive
        }
        if ((Get-FileHash $archive).Hash -ne '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31') {
            throw 'Unexpected WiX archive checksum'
        }
        Expand-Archive -LiteralPath $archive -DestinationPath $wix -Force
    }
    & "$wix\candle.exe" -nologo -arch x64 "-dVersion=$version" "-dApp=$app" -out target/package/Product.wixobj installer/Product.wxs
    if ($LASTEXITCODE) { throw 'MSI compilation failed' }
    & "$wix\light.exe" -nologo -sval -spdb -out $msi target/package/Product.wixobj
    if ($LASTEXITCODE) { throw 'MSI linking failed' }
    $bal = "$wix\WixBalExtension.dll"
    & "$wix\candle.exe" -nologo -ext $bal "-dVersion=$version" "-dPackage=$msi" -out target/package/Bundle.wixobj installer/Bundle.wxs
    if ($LASTEXITCODE) { throw 'Bundle compilation failed' }
    & "$wix\light.exe" -nologo -ext $bal -spdb -out $exe target/package/Bundle.wixobj
    if ($LASTEXITCODE) { throw 'Bundle linking failed' }
    Get-FileHash -LiteralPath $app,$msi,$exe | Format-List
} finally {
    Pop-Location
}
