# Changelog

All notable changes to **DualSense Bridge** are tracked here.

## [0.2.7] - 2027-01-01

### Fixed
- **Bluetooth Game Speaker Volume, Mute & Output Path Passthrough (*Horizon Zero Dawn Remastered* / `libScePad`)**:
  - Tracked per-game HID `0x02` audio state (`speaker_volume`, `headphone_volume`, `AudioOutputPath`, `SpeakerMute`, `HeadphoneMute`, `AudioOff`) in `GameAudioState` and added `BtProtocolState::build_bt_volume_regs_0x31` so periodic/silent-amp volume syncs preserve exact game-set speaker gain and mute flags instead of overwriting `c[5]` back to `0x64` (100%) and unmuting the speaker.
  - Enforced hardware `SpeakerMute` on `AllowAudioControl` (`output_path = 0/1` Headphones-only) and gated Bluetooth Opus (`0x93`/`0xD3`) encoding/streaming via `bt_opus_allowed_flag` so muted/zero-volume controller speakers transmit zero Opus frames and stay completely silent.
  - Preserved `game_audio` across Bluetooth reconnects while the virtual USB pad stays attached, resetting cleanly on audio stream close (`SET_INTERFACE(1, 0)`) or detach.
- **Bluetooth `0x39` Speaker Opus Jitter Cushion**:
  - Kept a 1-frame (10.67 ms) Opus jitter cushion in `double_mode` (`0x39`) instead of draining to 0 frames after startup, preventing periodic 21.33 ms `0x32` audio holes across Windows' 10 ms vs 10.67 ms USB URB beat.

## [0.2.6] - 2026-12-30

### Fixed
- **Bluetooth Game Lightbar Passthrough (*The Last of Us Part II* / `libScePad`)**:
  - Preserved non-zero in-game RGB colors in `GameNative` mode when co-set with `LightOut` (`0x02`), `LightOn` (`0x01`), or `ResetLights` (`0x08`), stripping conflicting `lightbar_setup` / `ResetLights` flags so Bluetooth firmware never fades out or pulses over game colors (and cleared both `LightOn` and `LightOut` in `StaticRgb` / `BatteryGradient`).
  - Fixed `PendingStateTx::push_usb_0x02` coalescing so fresh RGB updates clear stale `lightbar_setup` flags and pure `LightOut` clears stale RGB.
  - Kept game Lightbar state cached while BT is disconnected (and across `cleanup_bt_session` / `run_bluetooth_session` / `SET_INTERFACE(1, 0)` audio pauses while non-zero) so hot-switching USB cable ↔ Bluetooth without restarting the game immediately restores the game's color.
  - Added `rearm_lightbar_unlock` to re-unlock and re-apply the active Lightbar 450 ms after connect and upon Simple `0x01` → Enhanced `0x31` transitions (along with audio control/speaker init), and cleared `last_usb_output` dedup on synthetic Lightbar writes.

### Changed
- **Authentic Pure PlayStation Blue Default Lightbar Color**:
  - Replaced cyan-tinted default PlayStation Blue (`(0, 110, 255)` idle / `(0, 140, 255)` static) with pure `PLAYSTATION_BLUE_RGB = (0, 0, 255)` across `dualsense-usbip`, `bridge.rs`, `config.rs`, and `ui_win32.rs`.
  - Added automatic migration of legacy v0.2.5 `(0, 110, 255)` / `(0, 140, 255)` `settings.json` values to `(0, 0, 255)`.

## [0.2.5] - 2026-12-11

### Added
- **Always-Lit Idle Lightbar Setting (`When Not In Game` / `Вне игры (простой)`)**:
  - Added a dedicated setting in **Settings -> Triggers, Power & Lightbar** (`IdleLightbarMode` in [`config.rs`](crates/dualsense-win/src/config.rs) & [`ui_win32.rs`](crates/dualsense-win/src/ui_win32.rs)) to keep the Bluetooth DualSense visibly lit whenever you are on the desktop or not in a game: choose a single solid color (**PlayStation Blue**, **Amber**, **Emerald Green**, **Clean White**) or a live **Battery Charge Indicator** (Green ≥60%, Amber 25–59%, Red <25%).
  - In **Game Native** mode, the idle lightbar automatically stays lit on connect (re-armed after firmware boot fade so initial battery level is accurate), whenever Steam/desktop zeroes RGB outside games, and immediately when closing a game or detaching the virtual USB controller (`release_leds` / `LightOut` / audio stream close), while passing real in-game RGB colors straight through during gameplay.

## [0.2.4] - 2026-12-09

### Fixed
- **Audio / HD Haptics / Real-Time BT Streamer**:
  - Eliminated 100% CPU `TIME_CRITICAL` busy-spin & lock contention while an open 4-ch game stream is silent (`trim_haptics_to(0)` + `wait_for_audio_activity`).
  - Fixed permanent `VirtualPadHolder::drop` join-under-lock deadlock on shutdown and Standard <-> DualSense Edge controller swap (`stop()`, `ensure_virtual_pad()`, and lock-free `vds.speaker_volume_and_mute()` in `0x36` piggybacking).
  - Fixed PLL post-pop vs pre-pop setpoint mismatch (eliminating +21.3 ms unintended haptics buffering, self-inflicted drops, and ~20 ms speaker/haptics desync), stale `h.primed` ~170 ms wake lock-in, and producer/consumer preemption race in `push_usb_4ch_pcm_ex`.
  - Moved software speaker fade-out earlier (`380 ms` vs `450 ms` hardware mute) for click-free muting, fixed `test_play_sound` volume-restore race, flushed Butterworth IIR subnormal floats, removed redundant `speaker_out` double-lock, and skipped audio DSP when BT is disconnected.
- **USB/IP, HID, Triggers & Lightbar**:
  - Fixed superseded `OP_REQ_IMPORT` sessions leaking ghost URBs (explicitly shuts down old `TcpStream` and fences `read_exact_stoppable` + `device.submit`).
  - Fixed BT connect init race (completes HidHide cloaking and BT init sequence before publishing `g.active`), dark default `GameNative` connect Lightbar (illuminates PlayStation Blue immediately at configured brightness), live `BatteryGradient` tier updates, and Simple-BT `0x01` retry losing Feature `0x05` IMU calibration.
  - Fixed `IsoScheduler` Windows millisecond sleep overshoot, cancelled-URB heap spinning, and stale `next_due_us` on `SET_INTERFACE(alt=0)`; cleared `ResetLights` (`0x08`) conflict in Lightbar overrides; preserved classic rumble in `0x36` piggybacking when Ch 3/4 haptics are silent; fixed DualSense Edge 64B tail clearing; and offloaded `Test Lightbar` / trigger test reports off the UI thread while preserving `headphones_plugged` & `MicMute`.
- **Core Audio, UI, Updater & Installer**:
  - Fixed `is_start_with_windows_enabled()` always returning `false` when `--minimized` was present (`"path" --minimized`).
  - Fixed Core Audio container PnP VID/PID matching (`PKEY_DEVICE_CONTAINER_PNP_ID`), applied `Disable_SysFx -> PhysicalSpeakers/FullRange -> SetDeviceFormat` ordering, fixed UAC false loop & HRESULT aggregation in `win_audio.rs` and `configure-dualsense-audio.ps1` (also fixed C# `LPCGUID` / `BOOL` / `PROPVARIANT` ABI), and enabled `--configure-audio` UAC prompt in CLI mode.
  - Fixed `wnd_proc` re-entrant `&mut UiState` aliasing UB, cleared `GWLP_USERDATA` in `WM_DESTROY`, guarded `WM_DPICHANGED < 72`, detached invisible owners from tray `MessageBoxW` dialogs, handled `.spawn().is_err()` cleanly, fixed drive-root `--install-dir` quoting in `updater.rs`, and fixed canonical temp path self-delete & `Uninstall.ps1` `'`/`%` escaping in `dualsense-installer`.

### Optimized (Latency & Jitter)
- **-26.6 ms continuous HD haptics latency** (calibrated post-pop PLL + `prime_target` `96 -> 80` / `64 -> 52`) and **-18.7 ms avg wake-from-idle latency** (`0` stale silence trim + direct condvar prime wait).
- **-10.7 to -21.3 ms speaker Opus onset** (`double_mode` 2-frame startup `0x36` emit) and zero `urb_loop` Opus stalls via decoupled `push_usb_4ch_pcm_fast` + `drain_speaker_encoder`.
- Buffered 16 KB USB/IP TCP reader, zero-copy contiguous ISO Audio OUT fast path, inline `[u8; 64]` `last_usb_output`, `HighResWaitTimer` Weak-BT TX spacing, and lock reduction in `bt_audio_streamer_loop`.

## [0.2.3] - 2026-12-08

### Added
- **Automated 4-Channel Quadraphonic Audio Configurator & Volume Mixer 100% Enforcer**:
  - Added native Windows Core Audio configurator ([`win_audio.rs`](crates/dualsense-win/src/win_audio.rs)) accessible in 1 click via **Setup 4ch Audio** / **4-кан. звук** on the Main tab, Tray menu, or `DualSenseBridge.exe --configure-audio`, plus standalone [`scripts/windows/configure-dualsense-audio.ps1`](scripts/windows/configure-dualsense-audio.ps1).
  - Automatically configures active DualSense USB audio endpoints to **Quadraphonic (4-ch 48 kHz 16-bit PCM, `0x33`)**, Full-Range speakers, **Enhancements / Spatial APOs OFF** (`PKEY_AudioEndpoint_Disable_SysFx = 1`), Master Volume 100%, and unmuted 100% per-app Volume Mixer sliders (with automatic non-elevated session check whenever a game opens 4-ch UAC audio).
- **Hardware Test Lightbar Cycle & Live RGB Telemetry**:
  - Added a **Test Lightbar** / **Тест подсветки** button on the `Test` tab to verify Bluetooth RGB output in 1 click.
  - Added live `LED:#RRGGBB` telemetry in the Main tab metrics readout whenever a game updates lightbar colors.

### Fixed
- **Bluetooth Lightbar Unlock Timing & Immediate Color Sync**:
  - Paced Bluetooth connect initialization packets (`15 ms` spacing, `40 ms` settle delay after `build_bt_lightbar_unlock_0x31()`) so the `LIGHT_OUT` unlock never gets dropped before custom colors arrive, and immediately applies active Lightbar / Player LED settings on connect or when changed in Settings.

## [0.2.2] - 2026-12-08

### Fixed & Optimized
- **Audio, HD Haptics & Low-Latency Pipeline**:
  - Replaced `HANN16` decimation with a shift-invariant **4th-order Butterworth IIR LPF (`fc = 850 Hz` @ 48 kHz, -42.4 dB @ 2.85 kHz)** in `audio_pipe.rs`, eliminating decimation phase blind spots and aliasing crackle during continuous driving/surface vibration.
  - Fixed `opus_dyn.rs` interleaved-stereo Nyquist dither (`((i >> 1) & 1) == 0` at `±1.5e-5`), pre-encoded a valid `TOC = 0xF4` 200-byte silence frame, and removed double `encode_float` retries that corrupted CELT MDCT state.
  - Split `speaker_in` (`speaker_enc` + `speaker_out`) so audio encoding never holds the consumer lock, fixed `take_opus_frames(2)` partial-queue drops, bounded the USB-vs-BT clock PLL (`±600 µs`), prevented `0x36`+`0x32` splits, enabled opportunistic `0x36` embedded `0x02` state piggybacking, and eliminated heap allocations on the 94 Hz BT TX path via `[u8; 547]` stack buffers.
  - Preserved hardware `MicMute` (`0x10`), `HeadphoneMute` (`0x40`), and DualSense Edge byte 63 across BT output packets; fixed `PendingStateTx::push_usb_0x02` flag gating, Rumble v1/v2 reconciliation, Lightbar `0x08` clearing, and LPF byte `40` propagation.
  - Fixed `IsoScheduler` bounded wakeup & 5 ms catch-up window, coalesced ISO OUT packets, purged stale URBs on `OP_REQ_IMPORT` re-attach, and joined USB/IP client sockets cleanly on shutdown.
- **Windows HID, Bluetooth Checker & System Integration**:
  - Minimized HID handle access (`0` for feature control, overlapped read/write handles), split `ctrl_lock` from `write_lock`, and fixed `probe_bluetooth_radio` `DEVPROP_TYPE_STRING_LIST` parsing + `BluetoothFindFirstRadio` handle cleanup.
  - Offloaded `urb_loop` `SET_FEATURE` (`0x60..=0x7B`, `0x80`, `0x81`) and `Weak BT` non-trigger throttling onto `bt_output_tx_loop` so final rumble-OFF and LED packets are never dropped.
  - Hardened `is_bt_cloaked_in_hidhide` (full drive-less NT path check + fail-closed `--app-list`), verified exe path in `is_start_with_windows_enabled`, and added PID-suffixed driver scripts + single-line/BOM JSON parsing in `config.rs`.
- **Silent Updater, Installer & Win32 UI**:
  - Updated `updater.rs` to fail-closed `WINHTTP_OPTION_URL` redirect validation with `ERROR_INSUFFICIENT_BUFFER` retry, isolated asset JSON window scans, download cancellation support, and parented `ShellExecuteExW` (`--update --wait-pid <pid> --install-dir "<dir>"`) with clean `ERROR_CANCELLED` detection.
  - Updated `dualsense-installer` with `--wait-pid` (`OpenProcess` + `WaitForSingleObject`), `--install-dir`, skipping HidHide PS1 re-cloaking on updates, error fallback + relaunch on failed updates, `ping -n` self-delete / uninstall scripts, and System DPI awareness.
  - Fixed `&mut UiState` aliasing across `MessageBoxW`/`TrackPopupMenu`, `WM_DPICHANGED` GDI font use-after-free + outer window sizing, dark-styled `pb_update`, `driver_install_in_progress`/`action_in_progress`/`silent_upgraded` guards, async Main-tab buttons, idle 2D canvas repaint suppression, and remaining Russian UI localizations.

## [0.2.1] - 2026-12-08

### Fixed
- **Continuous HD Haptics Road/Engine Vibration Crackle Elimination**:
  - Replaced the nonlinear peak-hold 16:1 decimator with a normalized 16-tap **linear-phase Hann anti-aliasing decimator**, removing >1.5 kHz aliasing crackle during continuous driving/surface vibration.
  - Added a **1-frame (10.67 ms) elastic priming cushion** and a **±0.4 ms/tick USB-vs-BT clock PLL** in `bt_audio_streamer_loop` + raised controller double-frame jitter buffer floor to `48` (new default `bt_buffer_length = 48`, `max_haptic_latency_ms = 60`), preventing mid-vibration VCM starvation and buffer drops.
  - Fixed `bt_audio_streamer_loop` `slot_units` pacing after 1-frame fallbacks (eliminating 21.33 ms double-step underruns) and protected live Ch 3/4 HD haptics against non-zero classic rumble takeover polls.
- **Bluetooth Speaker Crackling & Vibration-to-Speaker Leakage Fixes**:
  - Raised speaker wake noise gate (`>= 4` samples > `-54 dBFS` or block peak > `-48 dBFS`), added a **4 ms fade-in/fade-out ramp**, `[-0.98, 0.98]` sinc clamp, Opus complexity `5`, and **SpeakerMute (`0x20`) 200 ms before** Opus stops.
  - Clamped game speaker gain to DualSense's safe `0x64` ceiling and enforced hardware `SpeakerMute` (`0x20`) + `0` speaker volume whenever speaker is disabled, muted, or silent (without muting or clicking 3.5 mm headphones).
  - Avoided mid-stream `0x36` + `0x32` audio holes by emitting single clean `0x36` packets whenever 1 Opus frame is ready.
- **Silent In-App Auto-Updater with Progress Bar**:
  - Downloading an update now streams live progress (`0..=100%`) on an in-app footer progress bar and runs the updater silently (`--update`, no Setup Wizard window) with automatic de-elevated relaunch.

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
