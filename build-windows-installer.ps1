# Build ytm-rs (Liquid Glass Edition) and package Windows .exe installer with Inno Setup.
# Usage (PowerShell on Windows):
#   powershell -ExecutionPolicy Bypass -File .\build-windows-installer.ps1

$ErrorActionPreference = "Stop"

Write-Host "=== 1. Checking Rust toolchain ===" -ForegroundColor Cyan
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Error "Rust/Cargo is not installed. Install it from https://rustup.rs/ and re-run this script."
}
rustc --version
cargo --version

Write-Host "`n=== 2. Building ytm-rs (release) ===" -ForegroundColor Cyan
cargo build --release

$exePath = Join-Path $PSScriptRoot "target\release\ytm-rs.exe"
if (-not (Test-Path $exePath)) {
    Write-Error "Build succeeded but $exePath was not found."
}
Write-Host "Built executable: $exePath" -ForegroundColor Green

Write-Host "`n=== 3. Locating Inno Setup Compiler (ISCC.exe) ===" -ForegroundColor Cyan
$iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (-not $iscc) {
    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    )
    $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}

if (-not $iscc) {
    Write-Host "Inno Setup 6 not found. Attempting install via winget..." -ForegroundColor Yellow
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        winget install --id JRSoftware.InnoSetup --silent --accept-package-agreements --accept-source-agreements
        $iscc = @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    }
}

if (-not $iscc) {
    Write-Warning "Inno Setup 6 (ISCC.exe) is not installed. Your compiled app is ready at: $exePath"
    Write-Host "Install Inno Setup 6 from https://jrsoftware.org/isdl.php and run: iscc installer\ytm-rs.iss"
    exit 0
}

Write-Host "Using ISCC: $iscc" -ForegroundColor Green
Write-Host "`n=== 4. Packaging Windows Installer (.exe) ===" -ForegroundColor Cyan
& $iscc (Join-Path $PSScriptRoot "installer\ytm-rs.iss")

$outDir = Join-Path $PSScriptRoot "installer\Output"
Write-Host "`nDone! Installer output in: $outDir" -ForegroundColor Green
Get-ChildItem $outDir -Filter "*.exe" | ForEach-Object { Write-Host "  -> $($_.FullName)" -ForegroundColor Green }
