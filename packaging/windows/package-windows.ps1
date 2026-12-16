# Deterministic Windows packager for xr-code-studio (xrcs.exe) + xr (xr.exe)
# Verifies ADR-003 (0% R.dll / libR imports via llvm-objdump PE import table),
# builds portable ZIP, and runs Inno Setup 6 (fail-closed).

param(
    [string]$Version = "0.1.0",
    [string]$XrRepo = "..\xr"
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
    if ($LASTEXITCODE -ne 0) { throw "cargo build xrcs-cli failed ($LASTEXITCODE)" }
    Copy-Item "target\release\xrcs.exe" (Join-Path $BinDir "xrcs.exe") -Force
} finally {
    Pop-Location
}

if (-not (Test-Path $XrRepo)) {
    throw "XrRepo not found at '$XrRepo' (fail-closed: xr.exe is required)"
}
Push-Location $XrRepo
try {
    cargo build --release --locked -p xr-cli
    if ($LASTEXITCODE -ne 0) { throw "cargo build xr-cli failed ($LASTEXITCODE)" }
    $xrExe = Join-Path $XrRepo "target\release\xr.exe"
    if (-not (Test-Path $xrExe)) { throw "xr.exe missing after build" }
    Copy-Item $xrExe (Join-Path $BinDir "xr.exe") -Force
} finally {
    Pop-Location
}

# ADR-003 PE import table check via llvm-objdump -p
$llvmObjdump = "C:\Program Files\LLVM\bin\llvm-objdump.exe"
if (-not (Test-Path $llvmObjdump)) {
    $cmd = Get-Command llvm-objdump -ErrorAction SilentlyContinue
    if ($cmd) { $llvmObjdump = $cmd.Source } else { throw "llvm-objdump.exe not found" }
}

foreach ($exe in @("xrcs.exe", "xr.exe")) {
    $p = Join-Path $BinDir $exe
    if (-not (Test-Path $p)) { throw "Missing required binary '$p'" }
    $imports = & $llvmObjdump -p $p | Out-String
    if ($LASTEXITCODE -ne 0) { throw "llvm-objdump -p failed for $exe ($LASTEXITCODE)" }
    if ($imports -notmatch '(?i)KERNEL32\.dll') {
        throw "PE import table self-check failed for $exe (KERNEL32.dll missing)"
    }
    if ($imports -match '(?i)(^|\s|[:\\])R(blas|lapack)?\.dll') {
        throw "ADR-003 violation: forbidden R DLL import found in $exe"
    }
}

Copy-Item (Join-Path $BinDir "*") $PortableDir -Force
Copy-Item (Join-Path $Root "LICENSE"), (Join-Path $Root "NOTICE.md"), (Join-Path $Root "README.md") $PortableDir -Force
$ZipPath = Join-Path $Root "dist\$PortableName.zip"
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
Compress-Archive -Path "$PortableDir\*" -DestinationPath $ZipPath

$Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $Iscc)) {
    throw "Inno Setup 6 ISCC.exe not found at '$Iscc' (fail-closed)"
}
& $Iscc (Join-Path $PSScriptRoot "xrcs-installer.iss")
if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe failed with exit code $LASTEXITCODE"
}

$SumsPath = Join-Path $Root "dist\SHA256SUMS-windows.txt"
Get-ChildItem (Join-Path $Root "dist\*.zip"), (Join-Path $Root "dist\*.exe") -ErrorAction SilentlyContinue |
    Get-FileHash -Algorithm SHA256 |
    ForEach-Object { "$($_.Hash.ToLower())  $(Split-Path $_.Path -Leaf)" } |
    Set-Content -Path $SumsPath -Encoding UTF8

Write-Host "Windows packaging complete. Checksums written to $SumsPath"
