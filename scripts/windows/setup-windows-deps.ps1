<#
.SYNOPSIS
    Automatically checks, downloads, and silently installs Windows dependencies for DualSenseBridge:
      1. usbip-win2 (REQUIRED)    — Official Microsoft-signed Virtual USB Host Controller driver
      2. HidHide    (RECOMMENDED) — Cloaks raw BT DualSense so Death Stranding 2 sees only 1 wired pad
      3. opus.dll   (OPTIONAL)    — Checks for 64-bit Opus runtime for BT Controller Speaker & 3.5mm Audio

.EXAMPLE
    # Auto-install missing usbip-win2 and HidHide (auto-elevates via UAC if needed):
    powershell -ExecutionPolicy Bypass -File .\scripts\windows\setup-windows-deps.ps1

    # Audit status without installing:
    powershell -ExecutionPolicy Bypass -File .\scripts\windows\setup-windows-deps.ps1 -CheckOnly
#>

[CmdletBinding()]
param(
    [switch]$CheckOnly,
    [switch]$SkipHidHide
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$ProgressPreference = "SilentlyContinue"

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $p = New-Object Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Find-Usbip {
    $paths = @(
        "C:\Program Files\USBip\usbip.exe",
        "C:\Program Files\usbip-win2\usbip.exe",
        "C:\Program Files (x86)\USBip\usbip.exe"
    )
    $found = $paths | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $found) {
        $cmd = Get-Command usbip.exe -ErrorAction SilentlyContinue
        if ($cmd) { $found = $cmd.Source }
    }
    return $found
}

function Find-HidHide {
    $paths = @(
        "C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
        "C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
    )
    $found = $paths | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $found) {
        $cmd = Get-Command HidHideCLI.exe -ErrorAction SilentlyContinue
        if ($cmd) { $found = $cmd.Source }
    }
    return $found
}

function Get-LatestGitHubAsset([string]$Repo, [string]$Pattern) {
    $headers = @{
        "Accept"     = "application/vnd.github+json"
        "User-Agent" = "DualSenseBridge-Setup"
    }
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $headers
    $asset = $rel.assets | Where-Object { $_.name -like $Pattern -and $_.name -notlike "*debug*" } | Select-Object -First 1
    if (-not $asset) {
        $asset = $rel.assets | Where-Object { $_.name -like $Pattern } | Select-Object -First 1
    }
    return $asset
}

Write-Host "=== DualSenseBridge Windows Auto-Installer ===" -ForegroundColor Cyan

$usbip = Find-Usbip
$hidhide = Find-HidHide
$needUsbip = -not $usbip
$needHidHide = (-not $SkipHidHide) -and (-not $hidhide)

if ($usbip)   { Write-Host "[OK]      usbip-win2 found: $usbip" -ForegroundColor Green }
else          { Write-Host "[MISSING] usbip-win2 (REQUIRED for Virtual Composite USB DualSense)" -ForegroundColor Red }

if ($hidhide) { Write-Host "[OK]      HidHide found: $hidhide" -ForegroundColor Green }
elseif ($SkipHidHide) { Write-Host "[SKIP]    HidHide skipped (-SkipHidHide)" -ForegroundColor DarkGray }
else          { Write-Host "[MISSING] HidHide (RECOMMENDED so Death Stranding 2 sees only 1 controller)" -ForegroundColor Yellow }

# Auto-elevate via UAC if we need to install drivers and aren't Administrator yet
if ((-not $CheckOnly) -and ($needUsbip -or $needHidHide) -and (-not (Test-IsAdmin))) {
    Write-Host "`nRequesting Administrator (UAC) elevation to auto-install missing drivers..." -ForegroundColor Cyan
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
    if ($SkipHidHide) { $argList += "-SkipHidHide" }
    $elev = Start-Process -FilePath "powershell.exe" -ArgumentList $argList -Verb RunAs -Wait -PassThru
    exit $elev.ExitCode
}

$rebootRequired = $false
$tempDir = Join-Path $env:TEMP "DualSenseBridge-Setup"

if (-not $CheckOnly -and ($needUsbip -or $needHidHide)) {
    New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
    $headers = @{ "User-Agent" = "DualSenseBridge-Setup" }

    try {
        if ($needUsbip) {
            $archPattern = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "*arm64*.exe" } else { "*x64*.exe" }
            Write-Host "`n[1/2] Fetching latest signed usbip-win2 release from GitHub..." -ForegroundColor Cyan
            $asset = Get-LatestGitHubAsset "vadimgrn/usbip-win2" $archPattern
            if (-not $asset) { throw "Could not find usbip-win2 asset matching $archPattern" }
            $usbipInstaller = Join-Path $tempDir $asset.name
            Write-Host "      Downloading $($asset.name)..." -ForegroundColor Gray
            Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $usbipInstaller -Headers $headers -UseBasicParsing
            Write-Host "      Installing usbip-win2 silently (/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART)..." -ForegroundColor Cyan
            $p = Start-Process -FilePath $usbipInstaller -ArgumentList "/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART" -Wait -PassThru
            if ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) {
                Write-Host "[OK]  usbip-win2 installed!" -ForegroundColor Green
                $rebootRequired = $true
            } else {
                throw "usbip-win2 installer exited with code $($p.ExitCode)"
            }
        }

        if ($needHidHide) {
            Write-Host "`n[2/2] Installing Nefarius HidHide..." -ForegroundColor Cyan
            $installedViaWinget = $false
            if (Get-Command winget -ErrorAction SilentlyContinue) {
                Write-Host "      Trying winget install Nefarius.HidHide..." -ForegroundColor Gray
                $wp = Start-Process -FilePath "winget" -ArgumentList "install --id Nefarius.HidHide --exact --silent --accept-package-agreements --accept-source-agreements" -Wait -PassThru -NoNewWindow
                if (($wp.ExitCode -eq 0 -or $wp.ExitCode -eq 3010) -and (Find-HidHide)) {
                    $installedViaWinget = $true
                    $rebootRequired = $true
                    Write-Host "[OK]  HidHide installed via winget!" -ForegroundColor Green
                }
            }
            if (-not $installedViaWinget) {
                Write-Host "      Downloading latest HidHide release from GitHub..." -ForegroundColor Gray
                $asset = Get-LatestGitHubAsset "nefarius/HidHide" "*x64*.exe"
                if (-not $asset) { $asset = Get-LatestGitHubAsset "nefarius/HidHide" "*.msi" }
                if (-not $asset) { throw "Could not find HidHide installer asset on GitHub" }
                $hhInstaller = Join-Path $tempDir $asset.name
                Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $hhInstaller -Headers $headers -UseBasicParsing
                if ($hhInstaller -like "*.msi") {
                    $hp = Start-Process -FilePath "msiexec.exe" -ArgumentList "/i `"$hhInstaller`" /qn /norestart" -Wait -PassThru
                } else {
                    $hp = Start-Process -FilePath $hhInstaller -ArgumentList "/exenoui /qn /norestart" -Wait -PassThru
                }
                if ($hp.ExitCode -eq 0 -or $hp.ExitCode -eq 3010) {
                    Write-Host "[OK]  HidHide installed!" -ForegroundColor Green
                    $rebootRequired = $true
                } else {
                    throw "HidHide installer exited with code $($hp.ExitCode)"
                }
            }
        }
    } finally {
        Remove-Item -Recurse -Force $tempDir -ErrorAction SilentlyContinue
    }
}

# Check optional opus.dll
$exeDirs = @(
    $PSScriptRoot,
    (Join-Path $PSScriptRoot "..\..\target\release"),
    (Join-Path $PSScriptRoot "..\..\dist\DualSenseBridge-Windows-x64"),
    (Get-Location).Path
) | Where-Object { Test-Path $_ }

$opusFound = $null
foreach ($d in $exeDirs) {
    foreach ($name in @("opus.dll", "libopus-0.dll")) {
        $cand = Join-Path $d $name
        if (Test-Path $cand) {
            $opusFound = (Resolve-Path $cand).Path
            break
        }
    }
    if ($opusFound) { break }
}

if ($opusFound) {
    Write-Host "`n[OK]       Opus runtime found: $opusFound" -ForegroundColor Green
} else {
    Write-Host "`n[OPTIONAL] opus.dll not found next to DualSenseBridge.exe" -ForegroundColor Yellow
    Write-Host "           Adaptive Triggers, HD Haptics (0x32), Gyro, Touchpad & LEDs work without it." -ForegroundColor DarkGray
    Write-Host "           Drop a 64-bit opus.dll next to DualSenseBridge.exe to also enable BT Speaker & 3.5mm Audio." -ForegroundColor DarkGray
}

if ($rebootRequired) {
    Write-Host "`n>>> Reboot Windows once to activate the newly installed usbip-win2 / HidHide kernel drivers! <<<" -ForegroundColor Yellow
}

Write-Host "`n=== Death Stranding 2 Checklist ===" -ForegroundColor Cyan
Write-Host "  1. Pair your DualSense / DualSense Edge in Windows Bluetooth Settings."
Write-Host "  2. In Steam -> Death Stranding 2 -> Properties -> Controller -> Disable Steam Input."
Write-Host "  3. Launch DualSenseBridge.exe (keep Synthetic MAC + HidHide enabled, Lightbar = Game Native)."
Write-Host "  4. Launch Death Stranding 2 — Adaptive Triggers, 4-ch HD Haptics, Speaker & BB LEDs work over Bluetooth!"
