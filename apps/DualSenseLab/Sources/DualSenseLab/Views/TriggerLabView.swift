import SwiftUI
import CDualSenseCore

/// Complete Adaptive Trigger Laboratory covering all official, unofficial, and legacy opcodes
/// with an interactive 10-zone resistance curve editor and live hardware status readback.
struct TriggerLabView: View {
    @EnvironmentObject var store: ControllerStore

    private let modes: [(UInt8, String)] = [
        (UInt8(DS_TRIG_OFF), "Off (0x05)"),
        (UInt8(DS_TRIG_FEEDBACK), "Feedback (0x21)"),
        (UInt8(DS_TRIG_WEAPON), "Weapon (0x25)"),
        (UInt8(DS_TRIG_VIBRATION), "Vibration (0x26)"),
        (UInt8(DS_TRIG_SLOPE_FEEDBACK), "Slope Feedback (0x21)"),
        (UInt8(DS_TRIG_MULTI_FEEDBACK), "10-Zone Feedback (0x21)"),
        (UInt8(DS_TRIG_MULTI_VIBRATION), "10-Zone Vibration (0x26)"),
        (UInt8(DS_TRIG_BOW), "Bow (0x22 Unofficial)"),
        (UInt8(DS_TRIG_GALLOPING), "Galloping (0x23 Unofficial)"),
        (UInt8(DS_TRIG_MACHINE), "Machine (0x27 Unofficial)"),
        (UInt8(DS_TRIG_SIMPLE_FEEDBACK), "Simple Feedback (0x01)"),
        (UInt8(DS_TRIG_SIMPLE_WEAPON), "Simple Weapon (0x02)"),
        (UInt8(DS_TRIG_SIMPLE_VIBRATION), "Simple Vibration (0x06)")
    ]

    private let presets = ["Off", "Pistol", "Shotgun", "Bow", "Machine Gun", "Gas Pedal", "Brake Pedal", "Sticky Mud", "Wave Detents"]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                // Header & Quick Presets
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Adaptive Trigger Laboratory (L2 & R2)")
                            .font(.system(size: 18, weight: .bold))
                        Text("Directly craft all 11-byte DualSense trigger opcodes and observe live hardware force/stop feedback.")
                            .font(.system(size: 12))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Toggle("Mirror L2 ↔ R2", isOn: $store.mirrorTriggers)
                        .toggleStyle(.switch)
                    Button("All Off") {
                        store.resetTriggersOff()
                    }
                    .buttonStyle(.bordered)
                }

                // Quick Presets Strip
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(presets, id: \.self) { name in
                            Button(name) {
                                store.applyTriggerPreset(name)
                            }
                            .buttonStyle(.borderedProminent)
                            .tint(name == "Off" ? .gray : .indigo)
                            .controlSize(.small)
                        }
                    }
                }

                // Motor power reduction
                GroupBox {
                    HStack(spacing: 14) {
                        Label("Trigger Motor Power", systemImage: "bolt.fill")
                            .font(.system(size: 12, weight: .semibold))
                        Slider(value: Binding(
                            get: { Double(store.triggerPowerReduction) },
                            set: { store.triggerPowerReduction = Int($0.rounded()); store.applyTriggerLab() }
                        ), in: 0...7, step: 1)
                        Text("\(100 - Int(Double(store.triggerPowerReduction) * 12.5))%")
                            .font(.system(size: 12, weight: .bold, design: .monospaced))
                            .frame(width: 48, alignment: .trailing)
                    }
                    .padding(4)
                }

                // Side-by-side L2 & R2 Editors
                HStack(alignment: .top, spacing: 16) {
                    triggerEditor(
                        title: "L2 Left Trigger",
                        accent: .cyan,
                        spec: $store.l2Spec,
                        pull: store.telemetry.input.l2,
                        stopLoc: store.telemetry.input.l2_stop_location,
                        forceStatus: store.telemetry.input.l2_force_status,
                        activeFx: store.telemetry.input.l2_active_effect
                    ) {
                        if store.mirrorTriggers { store.r2Spec = store.l2Spec }
                        store.applyTriggerLab()
                    }

                    triggerEditor(
                        title: "R2 Right Trigger",
                        accent: .orange,
                        spec: $store.r2Spec,
                        pull: store.telemetry.input.r2,
                        stopLoc: store.telemetry.input.r2_stop_location,
                        forceStatus: store.telemetry.input.r2_force_status,
                        activeFx: store.telemetry.input.r2_active_effect
                    ) {
                        if store.mirrorTriggers { store.l2Spec = store.r2Spec }
                        store.applyTriggerLab()
                    }
                }
            }
            .padding(20)
        }
    }

    private func triggerEditor(
        title: String,
        accent: Color,
        spec: Binding<DsTriggerSpec>,
        pull: UInt8,
        stopLoc: UInt8,
        forceStatus: UInt8,
        activeFx: UInt8,
        onCommit: @escaping () -> Void
    ) -> some View {
        let encoded = encodeBytes(spec.wrappedValue)
        return GroupBox {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text(title)
                        .font(.system(size: 14, weight: .bold))
                        .foregroundColor(accent)
                    Spacer()
                    Text("Pull \(pull) • Force \(forceStatus) • Stop \(stopLoc) • FX \(activeFx)")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundColor(.secondary)
                }

                // Live pull bar
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 5).fill(Color.white.opacity(0.08))
                        RoundedRectangle(cornerRadius: 5)
                            .fill(forceStatus == 1 ? Color.orange : (forceStatus == 2 ? Color.red : accent))
                            .frame(width: geo.size.width * CGFloat(pull) / 255.0)
                    }
                }
                .frame(height: 10)

                // Mode picker
                Picker("Mode", selection: Binding(
                    get: { spec.wrappedValue.mode },
                    set: {
                        spec.wrappedValue.mode = $0
                        onCommit()
                    }
                )) {
                    ForEach(modes, id: \.0) { item in
                        Text(item.1).tag(item.0)
                    }
                }

                // Mode-specific parameters
                modeControls(spec: spec, accent: accent, onCommit: onCommit)

                // Raw 11-byte hex block
                VStack(alignment: .leading, spacing: 4) {
                    Text("Encoded 11-Byte Trigger Block:")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundColor(.secondary)
                    Text(encoded.map { String(format: "%02X", $0) }.joined(separator: " "))
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundColor(accent)
                        .padding(6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.black.opacity(0.35))
                        .cornerRadius(6)
                }
            }
            .padding(6)
        }
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private func modeControls(spec: Binding<DsTriggerSpec>, accent: Color, onCommit: @escaping () -> Void) -> some View {
        let mode = Int32(spec.wrappedValue.mode)
        switch mode {
        case DS_TRIG_OFF:
            Text("Trigger resistance disabled (neutral spring return).")
                .font(.system(size: 11))
                .foregroundColor(.secondary)

        case DS_TRIG_FEEDBACK:
            byteSlider("Start Position (0–9)", value: spec.p0, range: 0...9, onCommit: onCommit)
            byteSlider("Strength (0–8)", value: spec.p1, range: 0...8, onCommit: onCommit)

        case DS_TRIG_WEAPON:
            byteSlider("Start Zone (2–7)", value: spec.p0, range: 2...7, onCommit: onCommit)
            byteSlider("End Zone (3–8)", value: spec.p1, range: 3...8, onCommit: onCommit)
            byteSlider("Strength (1–8)", value: spec.p2, range: 1...8, onCommit: onCommit)

        case DS_TRIG_VIBRATION:
            byteSlider("Start Position (0–9)", value: spec.p0, range: 0...9, onCommit: onCommit)
            byteSlider("Amplitude (1–8)", value: spec.p1, range: 1...8, onCommit: onCommit)
            byteSlider("Frequency (Hz)", value: spec.p2, range: 1...255, onCommit: onCommit)

        case DS_TRIG_SLOPE_FEEDBACK:
            byteSlider("Start Zone (0–8)", value: spec.p0, range: 0...8, onCommit: onCommit)
            byteSlider("End Zone (1–9)", value: spec.p1, range: 1...9, onCommit: onCommit)
            byteSlider("Start Strength (1–8)", value: spec.p2, range: 1...8, onCommit: onCommit)
            byteSlider("End Strength (1–8)", value: spec.p3, range: 1...8, onCommit: onCommit)

        case DS_TRIG_MULTI_FEEDBACK:
            zoneEqualizer(spec: spec, accent: accent, onCommit: onCommit)

        case DS_TRIG_MULTI_VIBRATION:
            byteSlider("Frequency (Hz)", value: spec.p2, range: 1...255, onCommit: onCommit)
            zoneEqualizer(spec: spec, accent: accent, onCommit: onCommit)

        case DS_TRIG_BOW:
            byteSlider("Start Zone (0–7)", value: spec.p0, range: 0...7, onCommit: onCommit)
            byteSlider("End Zone (1–8)", value: spec.p1, range: 1...8, onCommit: onCommit)
            byteSlider("Draw Strength (1–8)", value: spec.p2, range: 1...8, onCommit: onCommit)
            byteSlider("Snap-Back Force (1–8)", value: spec.p3, range: 1...8, onCommit: onCommit)

        case DS_TRIG_GALLOPING:
            byteSlider("Start Zone (0–8)", value: spec.p0, range: 0...8, onCommit: onCommit)
            byteSlider("End Zone (1–9)", value: spec.p1, range: 1...9, onCommit: onCommit)
            byteSlider("First Foot (0–6)", value: spec.p2, range: 0...6, onCommit: onCommit)
            byteSlider("Second Foot (1–7)", value: spec.p3, range: 1...7, onCommit: onCommit)
            byteSlider("Frequency (Hz)", value: spec.p4, range: 1...60, onCommit: onCommit)

        case DS_TRIG_MACHINE:
            byteSlider("Start Zone (0–8)", value: spec.p0, range: 0...8, onCommit: onCommit)
            byteSlider("End Zone (1–9)", value: spec.p1, range: 1...9, onCommit: onCommit)
            byteSlider("Amplitude A (0–7)", value: spec.p2, range: 0...7, onCommit: onCommit)
            byteSlider("Amplitude B (0–7)", value: spec.p3, range: 0...7, onCommit: onCommit)
            byteSlider("Frequency (Hz)", value: spec.p4, range: 1...255, onCommit: onCommit)
            byteSlider("Period (0.1s)", value: spec.p5, range: 1...60, onCommit: onCommit)

        default:
            byteSlider("Param 0 (0–255)", value: spec.p0, range: 0...255, onCommit: onCommit)
            byteSlider("Param 1 (0–255)", value: spec.p1, range: 0...255, onCommit: onCommit)
            byteSlider("Param 2 (0–255)", value: spec.p2, range: 0...255, onCommit: onCommit)
        }
    }

    private func zoneEqualizer(spec: Binding<DsTriggerSpec>, accent: Color, onCommit: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Interactive 10-Zone Force Equalizer (Click or Drag Bars 0–8)")
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(.secondary)
            HStack(spacing: 5) {
                ForEach(0..<10, id: \.self) { idx in
                    let val = getZone(spec.wrappedValue, idx)
                    VStack(spacing: 4) {
                        Text("\(val)")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundColor(val > 0 ? accent : .secondary)
                        GeometryReader { geo in
                            ZStack(alignment: .bottom) {
                                RoundedRectangle(cornerRadius: 4).fill(Color.white.opacity(0.08))
                                RoundedRectangle(cornerRadius: 4)
                                    .fill(accent)
                                    .frame(height: geo.size.height * CGFloat(val) / 8.0)
                            }
                            .contentShape(Rectangle())
                            .gesture(
                                DragGesture(minimumDistance: 0)
                                    .onChanged { g in
                                        let ratio = 1.0 - max(0, min(1, g.location.y / max(1, geo.size.height)))
                                        let newVal = UInt8((ratio * 8.0).rounded())
                                        if newVal != getZone(spec.wrappedValue, idx) {
                                            var copy = spec.wrappedValue
                                            setZone(&copy, idx, newVal)
                                            spec.wrappedValue = copy
                                            onCommit()
                                        }
                                    }
                            )
                        }
                        .frame(height: 86)
                        Text("Z\(idx)")
                            .font(.system(size: 9, design: .monospaced))
                            .foregroundColor(.secondary)
                    }
                }
            }
        }
    }

    private func byteSlider(_ label: String, value: Binding<UInt8>, range: ClosedRange<Int>, onCommit: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(label).font(.system(size: 11))
                Spacer()
                Text("\(value.wrappedValue)").font(.system(size: 11, weight: .bold, design: .monospaced)).foregroundColor(.cyan)
            }
            Slider(
                value: Binding(
                    get: { Double(value.wrappedValue) },
                    set: { value.wrappedValue = UInt8($0.rounded()); onCommit() }
                ),
                in: Double(range.lowerBound)...Double(range.upperBound),
                step: 1
            )
        }
    }

    private func encodeBytes(_ spec: DsTriggerSpec) -> [UInt8] {
        var s = spec
        var out = [UInt8](repeating: 0, count: 11)
        ds_encode_trigger(&s, &out)
        return out
    }

    private func getZone(_ s: DsTriggerSpec, _ i: Int) -> UInt8 {
        withUnsafeBytes(of: s.zones) { ptr in
            i < ptr.count ? ptr[i] : 0
        }
    }

    private func setZone(_ s: inout DsTriggerSpec, _ i: Int, _ val: UInt8) {
        withUnsafeMutableBytes(of: &s.zones) { ptr in
            if i < ptr.count { ptr[i] = val }
        }
    }
}
