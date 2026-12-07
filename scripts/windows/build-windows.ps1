<#
.SYNOPSIS
    Builds DualSenseBridge.exe in release mode on Windows x64, runs --selftest,
    and packages a clean portable folder at dist\DualSenseBridge-Windows-x64.
#>

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Push-Location $RepoRoot

try {
    Write-Host "=== Running unit tests (dualsense-core, dualsense-usbip, dualsense-win) ===" -ForegroundColor Cyan
    cargo test -p dualsense-core -p dualsense-usbip -p dualsense-win

    Write-Host "`n=== Building DualSenseBridge.exe (x86_64-pc-windows-msvc release) ===" -ForegroundColor Cyan
    cargo build --release -p dualsense-win

    $ExePath = Join-Path $RepoRoot "target\release\DualSenseBridge.exe"
    if (-not (Test-Path $ExePath)) {
        throw "Build succeeded but DualSenseBridge.exe was not found at $ExePath"
    }

    Write-Host "`n=== Running DualSenseBridge.exe --selftest ===" -ForegroundColor Cyan
    & $ExePath --selftest

    $DistDir = Join-Path $RepoRoot "dist\DualSenseBridge-Windows-x64"
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    Copy-Item -Force $ExePath (Join-Path $DistDir "DualSenseBridge.exe")
    Copy-Item -Force (Join-Path $PSScriptRoot "setup-windows-deps.ps1") (Join-Path $DistDir "setup-windows-deps.ps1")

    # Copy opus.dll / libopus-0.dll if user placed one in repo root or target/release
    foreach ($cand in @(
        (Join-Path $RepoRoot "opus.dll"),
        (Join-Path $RepoRoot "libopus-0.dll"),
        (Join-Path $RepoRoot "target\release\opus.dll"),
        (Join-Path $RepoRoot "target\release\libopus-0.dll")
    )) {
        if (Test-Path $cand) {
            Copy-Item -Force $cand $DistDir
            Write-Host "Bundled $(Split-Path -Leaf $cand) into dist folder." -ForegroundColor Green
        }
    }

    Write-Host "`n=== Package Ready ===" -ForegroundColor Green
    Write-Host "  Folder: $DistDir"
    Write-Host "  Binary: $(Join-Path $DistDir 'DualSenseBridge.exe')"
} finally {
    Pop-Location
}
