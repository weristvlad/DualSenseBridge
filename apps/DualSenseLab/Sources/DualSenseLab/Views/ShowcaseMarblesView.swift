import SwiftUI
import CDualSenseCore

/// Hero Showcase: 120 FPS 3D DualSense + Tilt-Driven Marbles Physics (Haptics + Speaker) + Live Touchpad Drawing + Full Button/Stick Telemetry.
struct ShowcaseMarblesView: View {
    @EnvironmentObject var store: ControllerStore
    @State private var cameraResetCounter = 0

    var body: some View {
        HSplitView {
            // LEFT / CENTER: 3D DualSense Stage + Marble Chamber HUD
            ZStack(alignment: .topLeading) {
                Controller3DSceneView(
                    visualState: store.visualState,
                    cameraResetTrigger: cameraResetCounter
                )
                .ignoresSafeArea(.all, edges: .bottom)

                // Top floating bar on 3D canvas
                HStack(spacing: 8) {
                    Toggle(isOn: $store.showMarbleChamber) {
                        Label("Marble Chamber", systemImage: "circle.hexagongrid.fill")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .toggleStyle(.button)
                    .tint(.cyan)
                    .controlSize(.small)

                    Toggle(isOn: $store.followImuOrientation) {
                        Label("6-DOF Tilt", systemImage: "gyroscope")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .toggleStyle(.button)
                    .tint(.blue)
                    .controlSize(.small)

                    Button {
                        store.recenterIMU()
                        cameraResetCounter += 1
                    } label: {
                        Label("Reset View", systemImage: "arrow.counterclockwise")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button {
                        store.shakeMarbles()
                    } label: {
                        Label("Shake Marbles!", systemImage: "sparkles")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.indigo)
                    .controlSize(.small)

                    Button {
                        store.selectedTab = .games
                    } label: {
                        Label("Games Arcade", systemImage: "arcade.stick.console.fill")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .buttonStyle(.bordered)
                    .tint(.mint)
                    .controlSize(.small)
                }
                .padding(12)

                // Bottom Marble Physics HUD overlay
                VStack {
                    Spacer()
                    HStack(alignment: .bottom) {
                        if store.showMarbleChamber {
                            MarbleChamberOverlay(
                                telemetry: store.telemetry,
                                material: store.marbleMaterial
                            )
                        }
                        Spacer()
                        // Live L/R Haptic + Speaker Level Mini-Meters
                        liveLevelsPill
                    }
                    .padding(14)
                }
            }
            .frame(minWidth: 660, maxWidth: .infinity, maxHeight: .infinity)

            // RIGHT PANEL: Marbles Controls + Touchpad Ink Canvas + Live Controls Inspector
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    marblesControlCard
                    touchpadCard
                    sticksAndTriggersCard
                    imuQuickCard
                }
                .padding(14)
            }
            .frame(minWidth: 350, idealWidth: 390, maxWidth: 450)
            .background(Color(red: 0.05, green: 0.06, blue: 0.10))
        }
        .onAppear {
            if store.showMarbleChamber {
                store.activeAudioSource = .marbles
                store.applyMarbleConfig()
            }
        }
    }

    private var liveLevelsPill: some View {
        HStack(spacing: 12) {
            levelBar(label: "HAP L", value: store.telemetry.hapticLevelL, color: .cyan)
            levelBar(label: "HAP R", value: store.telemetry.hapticLevelR, color: .purple)
            levelBar(label: "SPK", value: store.telemetry.speakerLevel, color: .mint)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.ultraThinMaterial)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(Color.white.opacity(0.12), lineWidth: 1)
        )
    }

    private func levelBar(label: String, value: Float, color: Color) -> some View {
        VStack(spacing: 4) {
            ZStack(alignment: .bottom) {
                RoundedRectangle(cornerRadius: 3)
                    .fill(Color.white.opacity(0.1))
                    .frame(width: 10, height: 34)
                RoundedRectangle(cornerRadius: 3)
                    .fill(color)
                    .frame(width: 10, height: CGFloat(max(0, min(1, value))) * 34)
            }
            Text(label)
                .font(.system(size: 8, weight: .bold, design: .monospaced))
                .foregroundColor(.secondary)
        }
    }

    private var marblesControlCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Label("Marbles Inside Controller", systemImage: "circle.hexagongrid.fill")
                        .font(.system(size: 13, weight: .bold))
                        .foregroundColor(.cyan)
                    Spacer()
                    Button(store.activeAudioSource == .marbles ? "Active" : "Enable") {
                        store.showMarbleChamber = true
                        store.activeAudioSource = .marbles
                        store.applyMarbleConfig()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(store.activeAudioSource == .marbles ? .green : .blue)
                    .controlSize(.mini)
                }

                Text("Tilt or shake the DualSense — feel each steel/glass ball roll and clack between your left and right palms while ringing through the built-in speaker!")
                    .font(.system(size: 11))
                    .foregroundColor(.secondary)

                Picker("Material", selection: $store.marbleMaterial) {
                    ForEach(MarbleMaterial.allCases) { m in
                        Text(m.label).tag(m)
                    }
                }
                .pickerStyle(.segmented)
                .onChange(of: store.marbleMaterial) { _, _ in store.applyMarbleConfig() }

                sliderRow(title: "Marbles", valueText: "\(store.marbleCount)") {
                    Slider(value: Binding(
                        get: { Double(store.marbleCount) },
                        set: { store.marbleCount = Int($0.rounded()); store.applyMarbleConfig() }
                    ), in: 1...24, step: 1)
                }

                sliderRow(title: "Bounciness", valueText: String(format: "%.0f%%", store.marbleBounciness * 100)) {
                    Slider(value: $store.marbleBounciness, in: 0.2...0.95)
                        .onChange(of: store.marbleBounciness) { _, _ in store.applyMarbleConfig() }
                }

                sliderRow(title: "Haptics Gain", valueText: String(format: "%.0f%%", store.marbleHapticGain * 100)) {
                    Slider(value: $store.marbleHapticGain, in: 0.0...2.2)
                        .onChange(of: store.marbleHapticGain) { _, _ in store.applyMarbleConfig() }
                }

                sliderRow(title: "Speaker Gain", valueText: String(format: "%.0f%%", store.marbleSpeakerGain * 100)) {
                    Slider(value: $store.marbleSpeakerGain, in: 0.0...1.8)
                        .onChange(of: store.marbleSpeakerGain) { _, _ in store.applyMarbleConfig() }
                }
            }
            .padding(4)
        }
    }

    private var touchpadCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("Live Touchpad Drawing", systemImage: "hand.draw.fill")
                        .font(.system(size: 13, weight: .bold))
                        .foregroundColor(.mint)
                    Spacer()
                    Text("1920 × 1080 • 2-Finger")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundColor(.secondary)
                }
                TouchpadCanvasView(
                    visualState: store.visualState,
                    onClear: { store.clearTouchpadCanvas() }
                )
                .equatable()
            }
            .padding(4)
        }
    }

    private var sticksAndTriggersCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                Label("Front Controls Telemetry", systemImage: "dpad.fill")
                    .font(.system(size: 13, weight: .bold))

                HStack(spacing: 14) {
                    stickPlot(
                        title: "L-Stick",
                        x: store.telemetry.input.lx,
                        y: store.telemetry.input.ly,
                        clicked: store.telemetry.isPressed(UInt32(DS_BTN_L3)),
                        accent: .cyan
                    )
                    stickPlot(
                        title: "R-Stick",
                        x: store.telemetry.input.rx,
                        y: store.telemetry.input.ry,
                        clicked: store.telemetry.isPressed(UInt32(DS_BTN_R3)),
                        accent: .purple
                    )
                    VStack(alignment: .leading, spacing: 8) {
                        triggerMiniBar(label: "L2", value: store.telemetry.input.l2, stop: store.telemetry.input.l2_stop_location, status: store.telemetry.input.l2_force_status)
                        triggerMiniBar(label: "R2", value: store.telemetry.input.r2, stop: store.telemetry.input.r2_stop_location, status: store.telemetry.input.r2_force_status)
                    }
                    .frame(maxWidth: .infinity)
                }

                // Active button pills
                let activeNames = activeButtonNames
                HStack {
                    Text("Pressed:")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundColor(.secondary)
                    Text(activeNames.isEmpty ? "None" : activeNames.joined(separator: " • "))
                        .font(.system(size: 11, weight: .bold, design: .monospaced))
                        .foregroundColor(activeNames.isEmpty ? .secondary : .cyan)
                        .lineLimit(2)
                }
            }
            .padding(4)
        }
    }

    private var imuQuickCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("6-Axis IMU (Calibrated)", systemImage: "gyroscope")
                        .font(.system(size: 13, weight: .bold))
                        .foregroundColor(.orange)
                    Spacer()
                    Button(store.telemetry.imu.drift_calibrating ? "Calibrating..." : "Zero Drift") {
                        store.startGyroDriftCalibration()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                    .disabled(store.telemetry.imu.drift_calibrating)
                }
                HStack(spacing: 12) {
                    imuValue("ROLL", store.telemetry.imu.roll_deg, "°")
                    imuValue("PITCH", store.telemetry.imu.pitch_deg, "°")
                    imuValue("YAW", store.telemetry.imu.yaw_deg, "°")
                }
                HStack(spacing: 12) {
                    imuValue("AX", store.telemetry.imu.accel_g.0, "g")
                    imuValue("AY", store.telemetry.imu.accel_g.1, "g")
                    imuValue("AZ", store.telemetry.imu.accel_g.2, "g")
                }
            }
            .padding(4)
        }
    }

    private func imuValue(_ label: String, _ v: Float, _ unit: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.system(size: 9, weight: .bold, design: .monospaced))
                .foregroundColor(.secondary)
            Text(String(format: "%+.1f%@", v, unit))
                .font(.system(size: 12, weight: .semibold, design: .monospaced))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(6)
        .background(Color.white.opacity(0.05))
        .cornerRadius(6)
    }

    private func stickPlot(title: String, x: UInt8, y: UInt8, clicked: Bool, accent: Color) -> some View {
        let nx = (CGFloat(x) - 128.0) / 128.0
        let ny = (CGFloat(y) - 128.0) / 128.0
        return VStack(spacing: 4) {
            ZStack {
                Circle()
                    .fill(clicked ? accent.opacity(0.28) : Color.white.opacity(0.06))
                    .overlay(Circle().stroke(clicked ? accent : Color.white.opacity(0.18), lineWidth: 1.5))
                    .frame(width: 66, height: 66)
                Path { p in
                    p.move(to: CGPoint(x: 33, y: 4)); p.addLine(to: CGPoint(x: 33, y: 62))
                    p.move(to: CGPoint(x: 4, y: 33)); p.addLine(to: CGPoint(x: 62, y: 33))
                }
                .stroke(Color.white.opacity(0.12), lineWidth: 1)
                .frame(width: 66, height: 66)

                Circle()
                    .fill(accent)
                    .frame(width: 10, height: 10)
                    .shadow(color: accent, radius: 4)
                    .offset(x: nx * 26, y: ny * 26)
            }
            Text("\(title) \(x),\(y)")
                .font(.system(size: 9, design: .monospaced))
                .foregroundColor(.secondary)
        }
    }

    private func triggerMiniBar(label: String, value: UInt8, stop: UInt8, status: UInt8) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label).font(.system(size: 10, weight: .bold, design: .monospaced))
                Spacer()
                Text("\(value)  st:\(status) @\(stop)")
                    .font(.system(size: 9, design: .monospaced))
                    .foregroundColor(.secondary)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 4).fill(Color.white.opacity(0.08))
                    RoundedRectangle(cornerRadius: 4)
                        .fill(status == 1 ? Color.orange : (status == 2 ? Color.red : Color.cyan))
                        .frame(width: geo.size.width * CGFloat(value) / 255.0)
                }
            }
            .frame(height: 8)
        }
    }

    private var activeButtonNames: [String] {
        var list: [String] = []
        let b = store.telemetry.input.buttons
        if (b & UInt32(DS_BTN_TRIANGLE)) != 0 { list.append("△") }
        if (b & UInt32(DS_BTN_CIRCLE)) != 0 { list.append("○") }
        if (b & UInt32(DS_BTN_CROSS)) != 0 { list.append("✕") }
        if (b & UInt32(DS_BTN_SQUARE)) != 0 { list.append("□") }
        if (b & UInt32(DS_BTN_L1)) != 0 { list.append("L1") }
        if (b & UInt32(DS_BTN_R1)) != 0 { list.append("R1") }
        if (b & UInt32(DS_BTN_L2_DIGITAL)) != 0 { list.append("L2") }
        if (b & UInt32(DS_BTN_R2_DIGITAL)) != 0 { list.append("R2") }
        if (b & UInt32(DS_BTN_L3)) != 0 { list.append("L3") }
        if (b & UInt32(DS_BTN_R3)) != 0 { list.append("R3") }
        if (b & UInt32(DS_BTN_CREATE)) != 0 { list.append("Create") }
        if (b & UInt32(DS_BTN_OPTIONS)) != 0 { list.append("Options") }
        if (b & UInt32(DS_BTN_PS)) != 0 { list.append("PS") }
        if (b & UInt32(DS_BTN_TOUCHPAD)) != 0 { list.append("TouchClick") }
        if (b & UInt32(DS_BTN_MIC_MUTE)) != 0 { list.append("Mute") }
        let dpadNames = ["↑", "↗", "→", "↘", "↓", "↙", "←", "↖"]
        if Int(store.telemetry.input.dpad) < dpadNames.count {
            list.append("D\(dpadNames[Int(store.telemetry.input.dpad)])")
        }
        return list
    }

    private func sliderRow<Content: View>(title: String, valueText: String, @ViewBuilder slider: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(title).font(.system(size: 11, weight: .medium))
                Spacer()
                Text(valueText).font(.system(size: 11, design: .monospaced)).foregroundColor(.cyan)
            }
            slider()
        }
    }
}
