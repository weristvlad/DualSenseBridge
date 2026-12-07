# Changelog

All notable changes to **DualSense Bridge** are tracked here.

## [0.1.0] - 2026-12-07

### Added
- Pure-Rust, zero-dependency Sony DualSense / DualSense Edge Bluetooth-to-USB adapter (`DualSenseBridge.exe`).
- Virtual Composite USB DualSense over USB/IP 1.1.1 (`dualsense-usbip`) exposing HID + 4-channel 48 kHz UAC 1.0 Audio/Haptics under one Windows `ContainerId`.
- Native Adaptive Triggers with non-blocking ordered `0x31` TX worker, trigger-state-aware forwarding, optional force cap, and full DualSense Edge 63-byte payload support.
- 4-channel HD Haptics over Bluetooth (`0x32` / `0x36` / `0x39`) with peak-preserving 48→3 kHz decimation, zero-hole frame gating, warm VCM jitter buffer, and toggleable Micro-Haptics & Texture Detail Boost (default Gain 100%).
- Controller Speaker & 3.5mm Headphone Audio via standalone `opus.dll` (CELT 10 ms CBR) + optional BT Mic Duplex (`0xD4`).
- Minimal Dark-Mode Win32 Settings window, anti-aliased GDI+ DualSense vector Hardware Test tab (live buttons, sticks, analog triggers, touchpad, sound & haptics), and System Tray icon with click-to-open & single-instance restore.
- Built-in GitHub Release auto-updater (`Check Updates` button, tray menu, and optional silent startup check).
- All-in-One Windows x64 Setup Wizard (`DualSenseBridge-Setup-x64.exe`) bundling `DualSenseBridge.exe`, `opus.dll`, signed `usbip-win2`, and `HidHide` with automatic HidHide cloaking and in-place updates.
