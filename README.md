# DualSense Bridge

> [!NOTE]
> **Disclaimer:** This project is **100% vibe coded** — but it works.

A minimalistic adapter to make **all Sony DualSense (and DualSense Edge) features work over Bluetooth on Windows** — no hardware dongle required, no bloated overlays, zero external Rust crate dependencies.

Windows games that use Sony's native PC controller SDK (`libScePad`) normally require a wired USB-C cable to unlock HD Haptics, Adaptive Triggers, and Controller Audio. **DualSense Bridge** exposes your Bluetooth-paired DualSense to Windows as a native composite USB DualSense (HID + 4-channel 48 kHz UAC 1.0 audio) over local USB/IP, translating all reports in real time.

## What Works Over Bluetooth

- **Adaptive Triggers** — full native force feedback (Weapon, Bow, Resistance, Vibration, Slope, etc.) with non-blocking ordered forwarding and optional force cap
- **HD Haptics** — 4-channel USB audio (Ch 3 & Ch 4) resampled to Sony's 3 kHz Bluetooth voice-coil stream with peak-preserving decimation and optional Micro-Haptics & Texture Detail Boost
- **Controller Speaker & 3.5mm Headphone Audio** — 48 kHz stereo audio via `opus.dll` (CELT 10 ms CBR) with automatic silent-amp muting and 3.5mm jack detection
- **Bluetooth Mic Duplex** — optional controller microphone forwarding (`0xD4` Opus → USB mic)
- **Gyro, Accelerometer & Touchpad** — factory IMU calibration (`0x05`) and 2-finger capacitive touchpad
- **Lightbar & Player LEDs** — game-native dynamic RGB, battery gradient, or static color
- **Bluetooth Adapter & Link Health Checker** — detects weak/older BT adapters (`LMP` version, counterfeit CSR8510, USB 3.0 interference, co-connected BT audio) and live packet jitter/latency, with a 1-click **Weak-BT Auto-Optimization** preset
- **Minimal 3-Tab Native Win32 UI (EN / RU)** — DPI-aware Dark-Mode UI split into **Main** (connection & BT health), **Settings** (2×2 grouped controls + instant English/Russian toggle), and **Test** (anti-aliased DualSense vector live tester), plus System Tray click-to-open
- **Built-in GitHub Auto-Updater** — checks GitHub Releases automatically (or via **Check Updates** / Tray menu), verifies download integrity, and updates in-place

## Quick Start (Windows)

1. Download **`DualSenseBridge-Setup-x64.exe`** from the [Releases](https://github.com/weristvlad/DualSenseBridge/releases) page and run it.
   - Installs `DualSenseBridge.exe`, `opus.dll`, signed `usbip-win2` (virtual USB), and `HidHide` (hides the raw BT device so games see only 1 wired controller).
   - Running a newer installer updates in-place cleanly without reinstalling drivers.
2. Reboot Windows once after first-time driver installation.
3. Pair your DualSense over Windows Bluetooth and launch **DualSense Bridge**.
4. **Recommended Windows settings for best haptics & triggers:**
   - Disable **Steam Input** for games with native DualSense support.
   - In `mmsys.cpl` → **Speakers (DualSense Wireless Controller)** → **Configure = Quadraphonic**, **Spatial Sound / Enhancements = OFF**, and keep the game's Windows Volume Mixer slider at **100%**.
   - Check that the status bar shows **HidHide: Cloaked (OK)** (if not, click **Cloak BT**).

## Repository Layout

- `crates/dualsense-core` — Pure-Rust, zero-dependency DualSense / DualSense Edge protocol encoder/decoder, CRC-32, Madgwick IMU fusion, trigger opcodes, and BT audio/haptics packet builders (with C ABI).
- `crates/dualsense-usbip` — Pure-Rust USB/IP 1.1.1 virtual composite USB DualSense (HID + 4-ch 48 kHz UAC 1.0 audio/haptics pipeline).
- `crates/dualsense-win` — Native Win32 Settings + 2D Hardware Test + System Tray Windows driver (`DualSenseBridge.exe`).
- `crates/dualsense-installer` — Standalone native Win32 all-in-one Setup Wizard (`DualSenseBridge-Setup-x64.exe`).
- `crates/ds-lab-cli` — CLI hardware/protocol inspector.
- `apps/DualSenseLab` — macOS SwiftUI hardware playground app.
- `docs/DUALSENSE_PROTOCOL.md` — DualSense USB & Bluetooth protocol reference.
- `scripts/windows/` — Windows MSVC build script & macOS MinGW cross-compiler installer builder.

## Building from Source

```bash
# Run unit tests (zero external crates)
cargo test --workspace

# Self-test virtual USB/IP DualSense + protocol pipeline
cargo run -p dualsense-win -- --selftest
```

- **On Windows (MSVC):**
  ```powershell
  powershell -ExecutionPolicy Bypass -File .\scripts\windows\build-windows.ps1
  ```
- **Cross-build all-in-one Windows x64 Setup Wizard from macOS** (requires `mingw-w64`, `cmake`, and `rustup target add x86_64-pc-windows-gnu`):
  ```bash
  ./scripts/windows/build-installer-macos.sh
  ```

## Versioning & Releases

Project version is tracked centrally in `VERSION`, `Cargo.toml` (`[workspace.package]`), `crates/dualsense-installer/Cargo.toml`, and `CHANGELOG.md`.

```bash
# Bump version across the workspace & installer
./scripts/bump-version.sh 0.2.0

# Tag and push — GitHub Actions automatically builds & publishes DualSenseBridge-Setup-x64.exe
git commit -am "Release v0.2.0"
git tag v0.2.0
git push origin main v0.2.0
```

## Credits & Protocol References

Built on protocol research and open-source tools from the community:
- [awalol/DS5Dongle](https://github.com/awalol/DS5Dongle)
- [yyusvf/ds5-bt-haptics](https://github.com/yyusvf/ds5-bt-haptics)
- [vadimgrn/usbip-win2](https://github.com/vadimgrn/usbip-win2)
- [nefarius/HidHide](https://github.com/nefarius/HidHide)
- [xiph/opus](https://github.com/xiph/opus)
- [dualshock-tools/dualshock-tools.github.io](https://github.com/dualshock-tools/dualshock-tools.github.io) (DualSense controller SVG vector, MIT License)
