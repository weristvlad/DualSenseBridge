import SwiftUI
import CDualSenseCore

/// Connectivity, Battery/Power, Firmware/Hardware Inspector (0x20, 0x22),
/// Live Reverse-Engineered 4-Device Multi-Pairing Slots (0x0B), IMU Calibration (0x05),
/// Power-Save Subsystem Switches & Live Raw HID Hex Inspector.
struct HardwareLabView: View {
    @EnvironmentObject var store: ControllerStore

    private let slotIcons = ["△ Triangle (1 LED)", "○ Circle (2 LEDs)", "✕ Cross (3 LEDs)", "□ Square (4 LEDs)"]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Hardware, Connectivity & Reverse-Engineering Lab")
                            .font(.system(size: 18, weight: .bold))
                        Text("Inspect live HID packets, CRC-32 stats, firmware metadata, 4-device pairing slots (0x0B), factory IMU calibration (0x05), and power-save flags.")
                            .font(.system(size: 12))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Button {
                        store.sendManualKeepAlivePing()
                    } label: {
                        Label("Ping Keep-Alive (RTT)", systemImage: "bolt.heart.fill")
                    }
                    .buttonStyle(.bordered)

                    Button {
                        store.refreshFeatureReports()
                    } label: {
                        Label("Re-Read Features", systemImage: "arrow.clockwise")
                    }
                    .buttonStyle(.borderedProminent)

                    Button {
                        store.powerOffController()
                    } label: {
                        Label("Power Off (0x08)", systemImage: "power")
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .disabled(!store.telemetry.connected || Int32(store.telemetry.transport) != DS_TRANSPORT_BLUETOOTH)
                }

                // Connectivity, Latency & Battery Grid
                HStack(alignment: .top, spacing: 14) {
                    GroupBox {
                        VStack(alignment: .leading, spacing: 8) {
                            Label("Link & Latency Telemetry", systemImage: "antenna.radiowaves.left.and.right")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.cyan)
                            kvRow("Transport", store.telemetry.transportName)
                            kvRow("Input Poll Rate", String(format: "%.1f Hz", store.telemetry.pollRateHz))
                            kvRow("Host Echo RTT", store.telemetry.rttMs > 0 ? String(format: "%.2f ms", store.telemetry.rttMs) : "Waiting for ping...")
                            kvRow("BT Audio TX Write", String(format: "%.2f ms", store.telemetry.btWriteLatencyMs))
                            kvRow("CRC-32 Pass / Fail", "\(store.telemetry.crcOkCount) / \(store.telemetry.crcFailCount)")
                            kvRow("Dropped Seq Frames", "\(store.telemetry.droppedSeqCount)")
                            kvRow("Keep-Alive Pings", "\(store.telemetry.keepAlivePings)")
                            kvRow("BT Audio/Hap Pkts", "\(store.telemetry.btAudioPacketsSent)")
                        }
                        .padding(4)
                    }

                    GroupBox {
                        VStack(alignment: .leading, spacing: 8) {
                            Label("Battery, Power & Dock Status", systemImage: "battery.100.bolt")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.green)
                            kvRow("Battery Level", "\(store.telemetry.input.battery_percent)% (raw \(store.telemetry.input.battery_raw_level)/10)")
                            kvRow("Charging State", store.telemetry.chargingDescription)
                            kvRow("USB Data Connected", store.telemetry.input.usb_data_connected ? "Yes" : "No")
                            kvRow("USB / Dock Power", store.telemetry.input.usb_power_connected ? "Yes" : "No")
                            kvRow("3.5mm Headphones", store.telemetry.input.headphone_plugged ? "Plugged" : "Unplugged")
                            kvRow("3.5mm Headset Mic", store.telemetry.input.mic_plugged ? "Plugged" : "Unplugged")
                            kvRow("IMU Sensor Temp", "\(store.telemetry.input.sensor_temp) (raw byte)")
                            kvRow("Status Bytes", String(format: "0x%02X  0x%02X  0x%02X", store.telemetry.input.status0, store.telemetry.input.status1, store.telemetry.input.status2))
                        }
                        .padding(4)
                    }
                }

                // 4-Device Multi-Pairing Slots (Feature Report 0x0B!)
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Label("4-Device Multi-Pairing Slots (Feature Report 0x0B)", systemImage: "laptopcomputer.and.iphone")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.mint)
                            Spacer()
                            Text(store.multiPairingInfo.valid ? "CRC \(store.multiPairingInfo.crc_valid ? "OK" : "FAIL") • FW Multi-Pair Active" : "Unavailable")
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundColor(.secondary)
                        }

                        if store.multiPairingInfo.valid {
                            let activeMac = formatMac(store.pairingInfo.host_mac)
                            let slots = [
                                store.multiPairingInfo.slots.0,
                                store.multiPairingInfo.slots.1,
                                store.multiPairingInfo.slots.2,
                                store.multiPairingInfo.slots.3
                            ]
                            HStack(spacing: 10) {
                                ForEach(0..<4, id: \.self) { i in
                                    let slot = slots[i]
                                    let macStr = formatMac(slot.host_mac)
                                    let isCurrentHost = slot.is_paired && macStr == activeMac
                                    VStack(alignment: .leading, spacing: 5) {
                                        HStack {
                                            Text("SLOT \(i + 1)")
                                                .font(.system(size: 10, weight: .black, design: .monospaced))
                                                .foregroundColor(isCurrentHost ? .mint : .secondary)
                                            Spacer()
                                            if isCurrentHost {
                                                Text("THIS MAC")
                                                    .font(.system(size: 8, weight: .black, design: .monospaced))
                                                    .padding(.horizontal, 5)
                                                    .padding(.vertical, 2)
                                                    .background(Color.mint)
                                                    .foregroundColor(.black)
                                                    .clipShape(Capsule())
                                            }
                                        }
                                        Text(slotIcons[i])
                                            .font(.system(size: 11, weight: .semibold))
                                        Text(slot.is_paired ? macStr : "Empty Slot")
                                            .font(.system(size: 11, weight: .bold, design: .monospaced))
                                            .foregroundColor(slot.is_paired ? .white : .secondary)
                                        Text(String(format: "Flag: 0x%02X", slot.flags))
                                            .font(.system(size: 9, design: .monospaced))
                                            .foregroundColor(.secondary)
                                    }
                                    .padding(10)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(isCurrentHost ? Color.mint.opacity(0.14) : Color.white.opacity(0.04))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 8)
                                            .stroke(isCurrentHost ? Color.mint : Color.white.opacity(0.08), lineWidth: 1)
                                    )
                                    .cornerRadius(8)
                                }
                            }
                            Text("Switch device: hold PS + (△/○/✕/□) for 3s. Pair new slot: power off controller, hold PS + (△/○/✕/□) for 5s until double-flash.")
                                .font(.system(size: 10))
                                .foregroundColor(.secondary)
                        }
                    }
                    .padding(4)
                }

                // Firmware (0x20), Hardware (0x22) & IMU Calibration (0x05)
                HStack(alignment: .top, spacing: 14) {
                    GroupBox {
                        VStack(alignment: .leading, spacing: 6) {
                            Label("Firmware & Hardware (0x20 / 0x22)", systemImage: "cpu.fill")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.purple)
                            kvRow("Build Date", "\(cStringFromTuple(store.firmwareInfo.build_date)) \(cStringFromTuple(store.firmwareInfo.build_time))")
                            kvRow("Update Version", String(format: "0x%04X", store.firmwareInfo.update_version))
                            kvRow("Main FW", formatFwVersion(store.firmwareInfo.main_fw_version))
                            kvRow("SBL Bootloader", formatFwVersion(store.firmwareInfo.sbl_fw_version))
                            kvRow("Venom MCU FW", formatFwVersion(store.firmwareInfo.venom_fw_version))
                            kvRow("Audio DSP FW", formatFwVersion(store.firmwareInfo.dsp_fw_version))
                            kvRow("Hardware Info", String(format: "0x%08X", store.firmwareInfo.hardware_info))
                            kvRow("PCB / Board ID", cStringFromTuple(store.hardwareInfo.board_id))
                            kvRow("Controller MAC", formatMac(store.pairingInfo.controller_mac))
                            kvRow("Active Host MAC", formatMac(store.pairingInfo.host_mac))
                        }
                        .padding(4)
                    }

                    GroupBox {
                        VStack(alignment: .leading, spacing: 6) {
                            Label("Factory IMU Calibration (0x05)", systemImage: "gyroscope")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.orange)
                            kvRow("Gyro Bias (P/Y/R)", "\(store.imuCalibration.gyro_bias.0), \(store.imuCalibration.gyro_bias.1), \(store.imuCalibration.gyro_bias.2)")
                            kvRow("Gyro Plus", "\(store.imuCalibration.gyro_plus.0), \(store.imuCalibration.gyro_plus.1), \(store.imuCalibration.gyro_plus.2)")
                            kvRow("Gyro Minus", "\(store.imuCalibration.gyro_minus.0), \(store.imuCalibration.gyro_minus.1), \(store.imuCalibration.gyro_minus.2)")
                            kvRow("Gyro Speed +/-", "\(store.imuCalibration.gyro_speed_plus) / \(store.imuCalibration.gyro_speed_minus) deg/s")
                            kvRow("Accel Plus (X/Y/Z)", "\(store.imuCalibration.accel_plus.0), \(store.imuCalibration.accel_plus.1), \(store.imuCalibration.accel_plus.2)")
                            kvRow("Accel Minus", "\(store.imuCalibration.accel_minus.0), \(store.imuCalibration.accel_minus.1), \(store.imuCalibration.accel_minus.2)")
                            Divider()
                            Text("Power-Save Subsystem Hardware Toggles (Output Byte 9):")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundColor(.secondary)
                            HStack(spacing: 12) {
                                Toggle("Touch Off", isOn: $store.powerSaveTouch)
                                Toggle("IMU Off", isOn: $store.powerSaveMotion)
                                Toggle("Haptics Off", isOn: $store.powerSaveHaptics)
                                Toggle("Audio Off", isOn: $store.powerSaveAudio)
                            }
                            .font(.system(size: 10))
                            .onChange(of: store.powerSaveTouch) { _, _ in store.applyPowerSave() }
                            .onChange(of: store.powerSaveMotion) { _, _ in store.applyPowerSave() }
                            .onChange(of: store.powerSaveHaptics) { _, _ in store.applyPowerSave() }
                            .onChange(of: store.powerSaveAudio) { _, _ in store.applyPowerSave() }
                        }
                        .padding(4)
                    }
                }

                // Live Raw HID Hex Inspector (with Changed-Byte Highlighting!)
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        Label("Live Raw HID Packet Inspector (Changed Bytes Highlighted in Cyan)", systemImage: "chevron.left.forwardslash.chevron.right")
                            .font(.system(size: 13, weight: .bold))
                            .foregroundColor(.cyan)

                        Text("Last Input Report (\(store.telemetry.lastRawInput.count) bytes):")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundColor(.secondary)
                        hexDiffGrid(current: store.telemetry.lastRawInput, previous: store.telemetry.prevRawInput)

                        if !store.telemetry.lastRawOutput.isEmpty {
                            Text("Last Output Report (\(store.telemetry.lastRawOutput.count) bytes):")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundColor(.secondary)
                            hexDiffGrid(current: store.telemetry.lastRawOutput, previous: store.telemetry.lastRawOutput)
                        }
                    }
                    .padding(6)
                }

                // 3D Asset Attribution (CC BY 4.0)
                GroupBox {
                    HStack(spacing: 10) {
                        Image(systemName: "cube.transparent.fill")
                            .foregroundColor(.cyan)
                        Text("3D Controller Asset: PlayStation 5 DualSense model by Taohid Animation (adapted via SafaElmali/dualsense-studio), licensed under CC BY 4.0. Bundled in Resources/ATTRIBUTION.md.")
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                        Spacer()
                    }
                    .padding(4)
                }
            }
            .padding(20)
        }
    }

    private func kvRow(_ key: String, _ value: String) -> some View {
        HStack {
            Text(key).font(.system(size: 11)).foregroundColor(.secondary)
            Spacer()
            Text(value).font(.system(size: 11, weight: .semibold, design: .monospaced))
        }
    }

    private func hexDiffGrid(current: [UInt8], previous: [UInt8]) -> some View {
        let rows = stride(from: 0, to: current.count, by: 16).map { start -> (Int, [UInt8]) in
            let end = min(start + 16, current.count)
            return (start, Array(current[start..<end]))
        }
        return VStack(alignment: .leading, spacing: 3) {
            ForEach(rows, id: \.0) { row in
                HStack(spacing: 4) {
                    Text(String(format: "%02X:", row.0))
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .foregroundColor(.secondary)
                        .frame(width: 24, alignment: .leading)
                    ForEach(0..<row.1.count, id: \.self) { j in
                        let idx = row.0 + j
                        let byte = row.1[j]
                        let changed = idx < previous.count && previous[idx] != byte
                        Text(String(format: "%02X", byte))
                            .font(.system(size: 10, weight: changed ? .black : .regular, design: .monospaced))
                            .foregroundColor(changed ? .black : (byte == 0 ? .secondary.opacity(0.6) : .white))
                            .padding(.horizontal, 3)
                            .padding(.vertical, 1)
                            .background(changed ? Color.cyan : Color.clear)
                            .cornerRadius(3)
                    }
                    Spacer()
                }
            }
        }
        .padding(8)
        .background(Color.black.opacity(0.45))
        .cornerRadius(8)
    }
}
