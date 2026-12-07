# Sony DualSense (CFI-ZCT1W / Edge) Reverse-Engineered Protocol Specification

This document consolidates open-source protocol research (`hid-playstation.c`, `SDL_hidapi_ps5.c`, Nielk1's trigger research, `DS5Dongle`, `ds5-bt-haptics`, `LinuxAudio4Dualsense5`) together with **direct live hardware verification** on a physical DualSense Wireless Controller (`VID=0x054C`, `PID=0x0CE6`, MAC `D4:2F:4B:A6:15:35`, Firmware `Mar 17 2026 16:18:15`, Update Version `0x0641`).

---

## 1. Device Identity & Transport Topology

| Property | DualSense | DualSense Edge |
| :--- | :--- | :--- |
| USB / BT Vendor ID | `0x054C` (1356) | `0x054C` (1356) |
| USB / BT Product ID | `0x0CE6` (3302) | `0x0DF2` (3570) |
| USB Composite Interfaces | Interface 0-2: USB Audio Class (4ch 48 kHz Out + 2ch 48 kHz Mic In); Interface 3: HID | Same |
| Bluetooth Profile | Classic Bluetooth HID (`UsagePage=0x01`, `Usage=0x05`, Vendor Pages `0xFF00`, `0xFF80`). **No A2DP / HFP** — all audio & haptics tunnel over HID reports `0x31`–`0x39`. | Same |

### Live Bluetooth HID Report Descriptor Summary (320 bytes, verified on FW `0641`)

| Report ID | Direction | Total Size (incl. ID) | Purpose |
| :--- | :--- | :--- | :--- |
| `0x01` | Input | 10 bytes (BT Simple) / 64 bytes (USB Full) | Basic gamepad over BT before enhanced mode; full report over USB |
| `0x02` | Output | 63 bytes (USB only) | Main USB Output Report (rumble, triggers, LEDs, audio routing) |
| `0x31` | Input / Output | **78 bytes** | Main BT Full Input Report, BT Mic Opus Duplex (`buf[3]==0xD4`), & BT Output Report |
| `0x32` | Output | **142 bytes** | BT 3 kHz HD Haptics (1 or 2 frames) & BT Audio Control (`0x11`) |
| `0x33` | Output | 206 bytes | BT Audio/Haptics extended container |
| `0x34` | Output | 270 bytes | BT Audio/Haptics extended container |
| `0x35` | Output | 334 bytes | BT Audio/Haptics extended container |
| `0x36` | Output | **398 bytes** | BT Single-Frame HD Haptics + 1× 200B Opus Speaker/Headset Audio (+ optional State) |
| `0x37` | Output | 462 bytes | BT Audio/Haptics extended container |
| `0x38` | Output | 526 bytes | BT Audio/Haptics extended container |
| `0x39` | Output | **547 bytes** | BT Double-Frame HD Haptics + 2× 200B Opus Speaker/Headset Audio |
| `0x05` | Feature | **41 bytes** | Factory IMU Calibration (Gyro & Accel bias + sensitivity) |
| `0x08` | Feature | 48 bytes | Bluetooth Link / Control |
| `0x09` | Feature | **20 bytes** | Pairing Info (Controller MAC + Active Host MAC) |
| `0x0B` | Feature | **42 bytes** | **4-Device Multi-Pairing Slots** (reverse-engineered live on FW `0641`!) |
| `0x20` | Feature | **64 bytes** | Firmware Info (build date/time, HW info, Main/SBL/Venom/DSP FW, Update Ver) |
| `0x22` | Feature | **64 bytes** | Hardware Info (HW/FW mirrors, MAC, PCB/MCU identifier e.g. `AP58508`) |
| `0x80`–`0x83` | Feature | 64 / 64 / 10 / 64 B | Factory Test / Diagnostics (avoid blind writes) |
| `0xF0`–`0xF7` | Feature | 64 / 64 / 16 / 64 / 8 / 547 / 8 B | Firmware Update / Bootloader / Auth (**DO NOT WRITE** outside official DFU) |

---

## 2. Bluetooth CRC-32 Checksums

All Bluetooth reports (except simple `0x01`) append a **4-byte little-endian IEEE 802.3 CRC-32** (`0xEDB88320`) computed over a **1-byte HIDP header seed** followed by `report[0 .. len-4]`:

| Direction / Type | Seed Byte | Verified Live |
| :--- | :--- | :--- |
| BT Input Report (`0x31`) | `0xA1` (DATA \| INPUT) | Yes |
| BT Output Report (`0x31`–`0x39`) | `0xA2` (DATA \| OUTPUT) | Yes (`IOHIDDeviceSetReport` accepted) |
| BT Feature Report GET (`0x05`, `0x09`, `0x0B`, `0x20`, `0x22`) | `0xA3` (DATA \| FEATURE) | Yes (5/5 matched exact hardware bytes) |
| BT Feature Report SET | `0x53` (SET_REPORT \| FEATURE) | Documented |

---

## 3. Enabling Full Telemetry over Bluetooth

When freshly connected over Bluetooth, the DualSense sends minimal 10-byte `0x01` reports (sticks, triggers, buttons only; no IMU, touchpad, battery, or trigger feedback). Reading any calibrated Feature Report (`0x05`, `0x09`, or `0x20`) or sending a valid `0x31` output report permanently switches the session into **Enhanced Mode** (`0x31`, 78 bytes).

---

## 4. Input Report Layout (Common 63-Byte Payload)

- **USB `0x01` (64 bytes):** `data[0] = 0x01`, common payload at `data[1..64]`.
- **BT `0x31` (78 bytes):** `data[0] = 0x31`, `data[1] = (seq << 4) | flags`, common payload at `data[2..65]`, padding `data[65..74]`, CRC-32 at `data[74..78]`.

### Common Payload Offsets (`p = &data[1]` USB, `p = &data[2]` BT)

| Payload Offset | Size | Field | Details |
| :--- | :--- | :--- | :--- |
| `0..3` | 4 B | `lx, ly, rx, ry` | Analogue sticks (`0x00`..`0xFF`, center `0x80`) |
| `4..5` | 2 B | `l2, r2` | Analogue triggers (`0x00` released .. `0xFF` fully pulled) |
| `6` | 1 B | `seq_number` | 8-bit report sequence / mode byte |
| `7` | 1 B | `buttons[0]` | Bits `0..3`: D-pad hat (`0`=N, `1`=NE, `2`=E, `3`=SE, `4`=S, `5`=SW, `6`=W, `7`=NW, `8`=Neutral); Bit 4: Square; Bit 5: Cross; Bit 6: Circle; Bit 7: Triangle |
| `8` | 1 B | `buttons[1]` | Bit 0: L1; Bit 1: R1; Bit 2: L2 digital; Bit 3: R2 digital; Bit 4: Create; Bit 5: Options; Bit 6: L3; Bit 7: R3 |
| `9` | 1 B | `buttons[2]` | Bit 0: PS; Bit 1: Touchpad Click; Bit 2: Mic Mute; *(DualSense Edge: Bit 4: Fn1, Bit 5: Fn2, Bit 6: Left Paddle, Bit 7: Right Paddle)* |
| `10` | 1 B | `buttons[3]` | Reserved / extra |
| `11..14` | 4 B | `packet_counter` | 32-bit LE monotonic packet sequence counter |
| `15..20` | 6 B | `gyro[3]` | Signed `i16` LE (Pitch/X, Yaw/Y, Roll/Z) |
| `21..26` | 6 B | `accel[3]` | Signed `i16` LE (X, Y, Z; `1g ≈ 8192`) |
| `27..30` | 4 B | `sensor_timestamp` | 32-bit LE 3 MHz free-running hardware clock (`0.3333 µs / tick`) |
| `31` | 1 B | `sensor_temp` | Signed `i8` IMU sensor temperature indicator |
| `32..35` | 4 B | `touch[0]` | Finger 1: `contact` (bit 7 = inactive, bits `0..6` = tracking ID), `x = b1 \| ((b2 & 0x0F) << 8)` (`0..1919`), `y = (b2 >> 4) \| (b3 << 4)` (`0..1079`) |
| `36..39` | 4 B | `touch[1]` | Finger 2: identical 4-byte packed format |
| `40` | 1 B | `touchpad_seq` | Reserved / touchpad frame marker |
| `41` | 1 B | `r2_feedback` | Low nibble (`0..3`): R2 physical stop/position (`0..9`, `9` = resting); High nibble (`4..7`): R2 force/feedback status (`0`=no load/ready, `1`=resisting/firing, `2`=fired) |
| `42` | 1 B | `l2_feedback` | Low nibble (`0..3`): L2 physical stop/position (`0..9`); High nibble (`4..7`): L2 force/feedback status |
| `43..46` | 4 B | `host_timestamp_echo` | Echo of `host_timestamp` sent in Output Report (`common[32..35]`) for RTT measurement |
| `47` | 1 B | `trigger_effect_state` | Low nibble: R2 active effect type (`0`=Off, `1`=Feedback, `2`=Weapon, `3`=Vibration); High nibble: L2 active effect type |
| `48..51` | 4 B | `device_timestamp` | 32-bit LE 3 MHz device clock |
| `52` | 1 B | `status[0]` | Low nibble (`0..3`): Battery level (`0..10` -> `min(lvl*10+5, 100)%`); High nibble (`4..7`): Charging state (`0`=Discharging, `1`=Charging, `2`=Full, `0xA`=Voltage/Temp Out of Range, `0xB`=Temp Error, `0xF`=Charging Error) |
| `53` | 1 B | `status[1]` | Bit 0: 3.5mm Headphone Detect; Bit 1: 3.5mm Mic Detect; Bit 2: Mic Muted; Bit 3: USB Data Connected; Bit 4: USB/Dock Power Connected; Bit 5: External Mic; Bit 6: Haptic Filter |
| `54` | 1 B | `status[2]` | Auxiliary status flags |
| `55..62` | 8 B | `checksum_aes` | 8-byte rolling firmware signature / integrity nonce |

---

## 5. Output Report Layout (Common 47-Byte Payload)

- **USB `0x02` (63 bytes):** `data[0] = 0x02`, common payload at `data[1..48]`, trailing zeros `data[48..63]`.
- **BT `0x31` (78 bytes):** `data[0] = 0x31`, `data[1] = (seq & 0x0F) << 4`, `data[2] = 0x10` (`DS_OUTPUT_TAG`), common payload at `data[3..50]`, trailing zeros `data[50..74]`, CRC-32 (`0xA2` seed) at `data[74..78]`.

### Common Payload Offsets (`c = &data[1]` USB, `c = &data[3]` BT)

| Offset | Field | Bitmask / Range |
| :--- | :--- | :--- |
| `0` | `valid_flag0` | `0x01`: Rumble v1, `0x02`: Haptics Select (set to use rumble, clear for audio haptics), `0x04`: R2 Trigger, `0x08`: L2 Trigger, `0x10`: HP Volume, `0x20`: Speaker Volume, `0x40`: Mic Volume, `0x80`: Audio Control |
| `1` | `valid_flag1` | `0x01`: Mute LED, `0x02`: Power Save / Mute, `0x04`: Lightbar RGB, `0x08`: Release LEDs to FW, `0x10`: Player LEDs, `0x20`: Haptic LPF, `0x40`: Motor Power Reduction, `0x80`: Audio Control 2 |
| `2` | `motor_right` | `0..255` (high-freq / right actuator rumble) |
| `3` | `motor_left` | `0..255` (low-freq / left actuator rumble) |
| `4` | `headphone_volume` | `0x00..0x7F` (0..127) |
| `5` | `speaker_volume` | `0x00` muted; safe PS5 hardware range `0x3D..0x64` (61..100, values > `0x64` overdrive amplifier) |
| `6` | `mic_volume` | `0x00..0x40` (0..64) |
| `7` | `audio_control` | `0x01`: Internal Mic, `0x02`: External Mic, `0x04`: Echo Cancellation, `0x08`: Noise Cancellation, `bits 4..5` Output Path (`0x00`=HP L/R, `0x10`=HP L/L, `0x20`=HP L + Spk R, `0x30`=Spk R only), `bits 6..7` Input Path |
| `8` | `mute_button_led` | `0x00`=Off, `0x01`=Solid Orange, `0x02`=Pulsing Orange |
| `9` | `power_save_control` | `0x01`: Touch Off, `0x02`: Motion Off, `0x04`: Haptics Off, `0x08`: Audio Off, `0x10`: Mute Mic, `0x20`: Mute Speaker, `0x40`: Mute Headphones, `0x80`: Mute Haptics |
| `10..20` | `r2_trigger[11]` | Right Adaptive Trigger Effect block (Byte 0 = Mode Opcode, Bytes 1..10 = Params) |
| `21..31` | `l2_trigger[11]` | Left Adaptive Trigger Effect block |
| `32..35` | `host_timestamp` | 32-bit LE timestamp echoed back in Input Report |
| `36` | `motor_power_reduction` | Bits `0..3`: Trigger power reduction (`0..7` × 12.5%); Bits `4..7`: Haptics power reduction (`0..7` × 12.5%) |
| `37` | `audio_control2` | Bits `0..2`: Speaker preamp gain (`0..7`, `2` = +6 dB); Bit `4` (`0x10`): Mic Beamforming Enable |
| `38` | `valid_flag2` | `0x01`: Haptic Low-Pass Filter Enable, `0x02`: Lightbar Setup Control (`[41]`), `0x04`: Rumble Emulation v2 (FW >= `0x0224`) |
| `39..40` | `reserved[2]` | `0x00, 0x00` |
| `41` | `lightbar_setup` | `0x01`: Light On (fade in), `0x02`: Light Out (fade out & unlock manual RGB on BT) |
| `42` | `led_brightness` | `0x00`=High, `0x01`=Medium, `0x02`=Low |
| `43` | `player_leds` | Bits `0..4`: 5 white LEDs (`0x04`=P1, `0x0A`=P2, `0x15`=P3, `0x1B`=P4, `0x1F`=All); Bit `5` (`0x20`): Instant change (no fade) |
| `44..46` | `lightbar_rgb` | `R, G, B` (`0..255` each) |

---

## 6. Adaptive Trigger Effect Opcodes (11-Byte Block)

| Opcode | Name | Classification | Parameters |
| :--- | :--- | :--- | :--- |
| `0x05` | **Off** | Official | All zeros; resets trigger stop to neutral |
| `0x21` | **Feedback** / **SlopeFeedback** / **MultiPosFeedback** | Official | 10-bit `activeZones` mask (`b1..b2`) + 10× 3-bit `forceZones` (`strength - 1`, `1..8`) packed LE in `b3..b6` |
| `0x25` | **Weapon** | Official | `startAndStopZones = (1<<start) \| (1<<end)` (`start: 2..7`, `end: start+1..8`) in `b1..b2`; `strength - 1` (`1..8`) in `b3` |
| `0x26` | **Vibration** / **MultiPosVibration** | Official | 10-bit `activeZones` in `b1..b2`; 10× 3-bit `amplitudeZones` (`amp - 1`, `1..8`) in `b3..b6`; `frequency` (Hz, `1..255`) in `b9` |
| `0x22` | **Bow** | Unofficial FW | `startAndStopZones` (`start: 0..8`, `end: start+1..8`) in `b1..b2`; `(strength-1) \| ((snapForce-1)<<3)` in `b3` |
| `0x23` | **Galloping** | Unofficial FW | `startAndStopZones` (`0..8`, `start+1..9`) in `b1..b2`; `(secondFoot) \| (firstFoot<<3)` in `b3`; `frequency` in `b4` |
| `0x27` | **Machine** | Unofficial FW | `startAndStopZones` (`0..8`, `start+1..9`) in `b1..b2`; `ampA \| (ampB<<3)` (`0..7`) in `b3`; `frequency` in `b4`; `period` (0.1s units) in `b5` |
| `0x01`, `0x02`, `0x06` | Simple Feedback / Weapon / Vibration | Legacy | Direct 0..255 raw byte parameters (no range clamping) |

*(Avoid `0xFC`–`0xFE` debug/calibration opcodes; they lock the trigger actuator until hardware pinhole reset.)*

---

## 7. Audio & HD Haptics Architecture (USB-C vs Bluetooth)

### 7.1 Wired USB-C Audio & Haptics
Over USB-C, the DualSense enumerates as a standard USB Audio Class device:
- **Output (4 channels @ 48 kHz):**
  - **Channels 1 & 2 (FL, FR):** Audio to 3.5mm Headphone Jack and/or Built-in Mono Speaker (routed via `audio_control` bits 4–5).
  - **Channels 3 & 4 (RL, RR):** Direct PCM audio waveform to the **Left & Right Voice-Coil Haptic Actuators (LRAs)**!
  - Note: Clear `valid_flag0` bit 1 (`HAPTICS_SELECT`) when driving audio haptics so firmware does not mute the VCM audio mixer.
- **Input (2 channels @ 48 kHz):** Built-in Dual-Mic Array (with hardware Echo Cancellation, Noise Cancellation, and Beamforming) or 3.5mm TRRS Headset Mic.

### 7.2 Bluetooth HD Haptics (`0x32`) & Opus Audio (`0x36` / `0x39`)
Over Bluetooth, DualSense tunnels **both** HD Haptics and full-band Stereo Audio directly inside HID Output Reports using tagged sub-packets (`0x11` audio config, `0x10` optional state snapshot, `0x12` haptics PCM, `0x13` internal speaker Opus, `0x16` 3.5mm headphone jack Opus):
- **Frame Period:** Exactly `512 / 48000 = 10.6667 ms` per frame (`93.75 Hz` single-frame, `46.875 Hz` double-frame).
- **HD Haptics Sub-packet (`0x12 | 0x80 = 0x92` single, `0xD2` double):** `64` bytes per frame = **32 stereo interleaved signed `int8` samples at 3,000 Hz** (`32 / 3000 = 10.6667 ms`).
- **Speaker (`0x13 | 0x80 = 0x93`) / Headphone (`0x16 | 0x80 = 0x96`) Opus Sub-packet:**
  - Take 512 stereo frames @ 48 kHz, linearly resample to **480 stereo frames** (10 ms nominal Opus frame played in lockstep with the 10.667 ms haptic clock), and encode with **Opus CELT-only, 48 kHz, Stereo, 10 ms, CBR 160 kbps -> exact 200 bytes/frame (`TOC = 0xF4`)**.
  - Verified natively on macOS using Apple's built-in `AudioToolbox` `AudioConverter` (`kAudioFormatOpus`).
- **Bluetooth Microphone Duplex (Experimental):**
  - Setting bit 0 of the `0x11` config mask (`0xFF` instead of `0xFE`) and unmuting mic causes the DualSense to stream **48 kHz mono 10 ms Opus frames (`TOC = 0xD4`)** back to the host inside **Input Report `0x31`** packets (`buf[3] == 0xD4`, Opus payload `buf[3 .. len-4]`).
  - Crucially, a driver MUST demux `0x31` packets by checking `buf[3] == 0xD4` (and/or packet header) so microphone Opus frames are routed to the Opus decoder and **never** misparsed as gamepad stick/button inputs!

---

## 8. Feature Reports Verified Live on Hardware (`FW 0641`, `Mar 17 2026`)

### 8.1 Feature Report `0x05` — IMU Calibration (41 bytes, CRC seed `0xA3`)
17 little-endian signed `i16` calibration constants at offsets `1..34`:
- Gyro Pitch/Yaw/Roll Bias (`1..6`), Plus/Minus (`7..18`), Speed Plus/Minus (`19..22`)
- Accel X/Y/Z Plus/Minus (`23..34`)
- Formula:
  - `gyro_deg_s[i] = (raw - bias) * (speed_plus + speed_minus) / (|plus - bias| + |minus - bias|)`
  - `accel_g[i] = (raw - (plus + minus)/2) * 2.0 / (plus - minus)`

### 8.2 Feature Report `0x09` — Pairing Info (20 bytes, CRC seed `0xA3`)
- `buf[1..7]`: Controller Bluetooth MAC (little-endian; live: `D4:2F:4B:A6:15:35`)
- `buf[7..10]`: Bluetooth Class of Device (`08 25 00` = `0x002508`, Gamepad)
- `buf[10..16]`: Currently paired Host MAC (little-endian; live: `5C:E9:1E:95:31:77`)

### 8.3 Feature Report `0x0B` — 4-Device Multi-Pairing Slots (42 bytes, CRC seed `0xA3`)
**Live reverse-engineered on Firmware `0641` (`Mar 17 2026`)!**
```
Offset  Size  Field
0x00    1 B   Report ID (0x0B)
0x01    6 B   Controller Bluetooth MAC (LE)
0x07    3 B   Bluetooth Class of Device (08 25 00)
0x0A    7 B   Slot 0 (PS + Triangle, 1 LED): [0]=slot_flags/type, [1..6]=Host MAC (LE, 00s if empty)
0x11    7 B   Slot 1 (PS + Circle,   2 LEDs): [0]=slot_flags/type, [1..6]=Host MAC (LE)
0x18    7 B   Slot 2 (PS + Cross,    3 LEDs): [0]=slot_flags/type, [1..6]=Host MAC (LE)
0x1F    7 B   Slot 3 (PS + Square,   4 LEDs): [0]=slot_flags/type, [1..6]=Host MAC (LE)
0x26    4 B   CRC-32 (seed 0xA3)
```
Live capture from `D4:2F:4B:A6:15:35`:
- Slot 0 (△): `flags=0x00`, Host MAC `5C:E9:1E:95:31:77` (active macOS host!)
- Slot 1 (○): Empty (`00:00:00:00:00:00`)
- Slot 2 (✕): `flags=0x01`, Host MAC `18:69:45:43:06:98` (paired host #2)
- Slot 3 (□): Empty (`00:00:00:00:00:00`)

### 8.4 Feature Report `0x20` — Firmware Info (64 bytes, CRC seed `0xA3`)
- `buf[1..12]`: Build Date ASCII (`"Mar 17 2026"`)
- `buf[12..20]`: Build Time ASCII (`"16:18:15"`)
- `buf[20..22]`: `fw_type` (`u16` LE, live `0x0003`)
- `buf[22..24]`: `sw_series` (`u16` LE, live `0x000E`)
- `buf[24..28]`: `hardware_info` (`u32` LE, live `0x00000916`)
- `buf[28..32]`: `main_fw_version` (`u32` LE, live `0x010D000A` -> `1.13.0010`)
- `buf[32..44]`: `device_info` (12 bytes)
- `buf[44..46]`: `update_version` (`u16` LE, live `0x0641`)
- `buf[48..52]`: `sbl_fw_version` (`u32` LE, live `0x0004000E`)
- `buf[52..56]`: `venom_fw_version` (`u32` LE, live `0x0002000A`)
- `buf[56..60]`: `dsp_fw_version` (`u32` LE, live `0x0000000A`)

### 8.5 Feature Report `0x22` — Hardware Info (64 bytes, CRC seed `0xA3`)
- `buf[1..3]`: `fw_type` (`u16` LE)
- `buf[3..7]`: `hardware_info` (`u32` LE)
- `buf[7..11]`: `main_fw_version` (`u32` LE)
- `buf[17..23]`: Controller MAC (LE)
- `buf[23..27]`: `venom_fw_version` (`u32` LE)
- `buf[27..31]`: `dsp_fw_version` (`u32` LE)
- `buf[45..52]`: Hardware / PCB string (ASCII, live `"AP58508"`)
- `buf[53..57]`: `sbl_fw_version` (`u32` LE)
- `buf[60..64]`: CRC-32 (`0xA3` seed)
