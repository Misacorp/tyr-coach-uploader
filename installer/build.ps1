# Builds target\Tyr-Coach-Uploader-<version>.msi with WiX 3.14, which GitHub's Windows machines have.
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot\.."
cargo build --release --locked
if ($LASTEXITCODE) { exit 1 }
$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
$program = "target\release\tyr-coach-uploader.exe"
$wix = Join-Path $env:WIX "bin"
$msi = "target\Tyr-Coach-Uploader-$version.msi"
& "$wix\candle.exe" -nologo -arch x64 -ext WixUtilExtension "-dVersion=$version" "-dProgram=$program" -out target\uploader.wixobj installer\uploader.wxs
if ($LASTEXITCODE) { exit 1 }
& "$wix\light.exe" -nologo -ext WixUtilExtension -spdb -out $msi target\uploader.wixobj
if ($LASTEXITCODE) { exit 1 }
$hash = (Get-FileHash $msi -Algorithm SHA256).Hash.ToLower()
"$hash  $(Split-Path $msi -Leaf)" | Set-Content "$msi.sha256"
Get-Item $msi, $program | Select-Object Name, Length | Format-Table
