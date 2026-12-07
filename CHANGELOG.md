# Changelog

All notable changes to **DualSense Bridge** are tracked here.

## [0.2.0] - 2026-12-07

### Added
- **3-Tab DPI-Aware Win32 UI (`Main` | `Settings` | `Test`)** with full Per-Monitor-V2 DPI scaling (`GetDpiForWindow` / `AdjustWindowRectExForDpi` / `WM_DPICHANGED`) and native keyboard `Tab` navigation.
- **English (default) & Russian UI Localization** (`i18n.rs`) with instant live language switching in `Settings -> Interface & Updates`.
- **Cleanly Grouped 2×2 Settings Layout** (`Bridge & Transport`, `Haptics & Triggers`, `Audio & Lighting`, `Interface & Updates`).
- **Bluetooth Adapter & Link Health Checker** on the `Main` tab: probes the active Windows Bluetooth radio (`LMP` version, chipset/USB 3.0 interference, counterfeit CSR8510 / budget RTL8761B detection, co-connected BT audio devices) plus live link telemetry (Input Hz, Jitter ms, TX write ms, spikes, audio stalls, drops) with a **1-click Weak-BT Auto-Optimization** toggle (`Optimize Weak BT` / `Restore Low-Latency`).
- **HidHide Uncloak button** inside Settings and **automatic HidHide uncloaking + UAC self-elevation** in `Uninstall.ps1`.

### Changed & Optimized (Ultra-Low Latency)
- **Eliminated 30 Hz `LoadLibraryW("opus.dll")` loader-lock stalls** from the UI Test tab timer via cached dependency status and lock-free atomics.
- **Decoupled 250 Hz BT input thread from BT output writes**: replaced 16-deep output FIFO with a 1-slot flag-merging state coalescer + async volume/keepalive queue so trigger & rumble updates never queue behind stale packets or stall input reads.
- **Minimized Windows kernel HID input latency** (`HidD_SetNumInputBuffers(2)` + `HidD_FlushQueue`), separated synchronous feature / overlapped write (45 ms timeout + `CancelIoEx`) / overlapped read handles, and elevated `ds-win-watcher`, `ds-win-bt-state`, `usbip-client`, and `IsoScheduler` to `THREAD_PRIORITY_HIGHEST`.
- **Unified Bluetooth audio `pkt_counter` pre-increment** across `0x32`/`0x36`/`0x39`, removed extra Opus priming frame (-10.7..21.3 ms speaker latency), fixed 42.67 ms double-sleep resync stall, switched idle audio streamer to Condvar wakeup (0% idle CPU), and added a zero-alloc USB/IP stack fast path.
- **Crisp full-precision DualSense SVG vector** on the Test tab (fixed scientific-notation rounding & subpath closing, DPI-scaled HUD, and clean `GdiplusShutdown`).

### Fixed
- Clamped `amp_a`/`amp_b` to `0..=7` in `encode_machine` (`triggers.rs`), fixed `0x36` header flags when Opus frame is absent (`haptics.rs`), and hardened `classify_input_packet` against stick false positives (`reports.rs`).
- Cleared both `0x0C` rumble-emulation bits in `patch_usb_output_0x02_ext` when HD haptics is active; restored full `0..127` 3.5 mm headphone volume curve and unlocked BT lightbar (`0x02`) on connect.
- Added inaudible `-120 dBFS` dither in `opus_dyn.rs` so silent 48 kHz frames always encode as valid 200-byte CBR frames.
- Fixed UTF-8 slicing panic and added `Content-Length` truncation + post-redirect URL validation in the GitHub auto-updater (`updater.rs`).
- Fixed HidHide cloak check, `RegCloseKey` handle leak, `timeBeginPeriod`/`timeEndPeriod` pairing, `active_gen` stale USB/IP attach guard, `is_virtual_usbip_path` serial check, atomic config saves, and retry file writes + DPI scaling in `DualSenseBridge-Setup-x64.exe`.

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
