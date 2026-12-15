# Deterministic Windows packager for xr-code-studio (xrcs.exe) + xr (xr.exe)
# Verifies ADR-003 (0% R.dll / libR imports), builds portable ZIP, and optionally runs Inno Setup.

param(
    [string]$Version = "0.1.0",
    [string]$XrRepo = "..\xr-devel"
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$Stage = Join-Path $Root "dist\win-stage"
$BinDir = Join-Path $Stage "bin"
$PortableName = "xrcs-v$Version-x86_64-pc-windows-msvc"
$PortableDir = Join-Path $Root "dist\$PortableName"

New-Item -ItemType Directory -Force -Path $BinDir, $PortableDir | Out-Null

Push-Location $Root
try {
    cargo build --release --locked -p xrcs-cli
    Copy-Item "target\release\xrcs.exe" (Join-Path $BinDir "xrcs.exe") -Force
} finally {
    Pop-Location
}

if (Test-Path $XrRepo) {
    Push-Location $XrRepo
    try {
        cargo build --release --locked -p xr-cli
        Copy-Item "target\release\xr.exe" (Join-Path $BinDir "xr.exe") -Force
    } finally {
        Pop-Location
    }
}

# ADR-003 PE import check: ensure zero R.dll / libR imports in toolchain binaries
foreach ($exe in @("xrcs.exe", "xr.exe")) {
    $p = Join-Path $BinDir $exe
    if (Test-Path $p) {
        $bytes = [System.IO.File]::ReadAllBytes($p)
        $ascii = [System.Text.Encoding]::ASCII.GetString($bytes)
        if ($ascii -match "R\.dll|Rblas\.dll|Rlapack\.dll|Rf_eval") {
            throw "ADR-003 violation: forbidden R DLL symbol found in $exe"
        }
    }
}

Copy-Item (Join-Path $BinDir "*") $PortableDir -Force
Copy-Item (Join-Path $Root "LICENSE"), (Join-Path $Root "NOTICE.md"), (Join-Path $Root "README.md") $PortableDir -Force
$ZipPath = Join-Path $Root "dist\$PortableName.zip"
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
Compress-Archive -Path "$PortableDir\*" -DestinationPath $ZipPath

$Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (Test-Path $Iscc) {
    & $Iscc (Join-Path $PSScriptRoot "xrcs-installer.iss")
}

$SumsPath = Join-Path $Root "dist\SHA256SUMS-windows.txt"
Get-ChildItem (Join-Path $Root "dist\*.zip"), (Join-Path $Root "dist\*.exe") -ErrorAction SilentlyContinue |
    Get-FileHash -Algorithm SHA256 |
    ForEach-Object { "$($_.Hash.ToLower())  $(Split-Path $_.Path -Leaf)" } |
    Set-Content -Path $SumsPath -Encoding UTF8

Write-Host "Windows packaging complete. Checksums written to $SumsPath"
