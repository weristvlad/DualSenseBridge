@echo off
setlocal
title DualSenseBridge — Windows Build & Launch

echo ============================================================
echo   DualSenseBridge — Native Windows Driver Build ^& Launch
echo ============================================================
echo.

set "ROOT=%~dp0"
if not exist "%ROOT%scripts\windows\build-windows.ps1" (
    if exist "%~dp0..\..\scripts\windows\build-windows.ps1" (
        for %%I in ("%~dp0..\..") do set "ROOT=%%~fI\"
    )
)

where cargo >nul 2>nul
if errorlevel 1 (
    echo [!] Rust (cargo) was not found in PATH.
    echo     Install Rust for Windows (MSVC):
    echo       winget install Rustlang.Rustup
    echo     or download from https://rustup.rs
    echo     (Also install Visual Studio Build Tools - "Desktop development with C++".)
    echo.
    pause
    exit /b 1
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%scripts\windows\build-windows.ps1"
if errorlevel 1 (
    echo.
    echo [FAIL] Build failed. Check the error above (make sure Visual Studio C++ Build Tools are installed).
    echo.
    pause
    exit /b 1
)

echo.
echo [OK] Launching DualSenseBridge.exe...
start "" "%ROOT%dist\DualSenseBridge-Windows-x64\DualSenseBridge.exe"
exit /b 0
