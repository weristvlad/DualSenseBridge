import SwiftUI
import CDualSenseCore

/// HD Voice-Coil Haptics Synthesizer (BT 0x32 3kHz & USB 4ch 48kHz) + Classic/v2 Rumble Lab.
struct HapticsLabView: View {
    @EnvironmentObject var store: ControllerStore

    private let synthModes: [(UInt8, String, String)] = [
        (UInt8(DS_SYNTH_SILENT), "Silent", "speaker.slash"),
        (UInt8(DS_SYNTH_PURE_TONE), "Pure Tone", "waveform"),
        (UInt8(DS_SYNTH_FREQ_SWEEP), "Freq Sweep", "waveform.path"),
        (UInt8(DS_SYNTH_FOOTSTEPS), "Footsteps", "figure.walk"),
        (UInt8(DS_SYNTH_RAIN), "Rain Drops", "cloud.rain.fill"),
        (UInt8(DS_SYNTH_TERRAIN), "Terrain Texture", "mountain.2.fill"),
        (UInt8(DS_SYNTH_ENGINE), "Engine RPM", "engine.combustion.fill"),
        (UInt8(DS_SYNTH_IMPACT_LOOP), "Impact Waves", "burst.fill"),
    ]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Dual-Actuator HD Haptics & Rumble Lab")
                            .font(.system(size: 18, weight: .bold))
                        Text("Drive the linear voice-coil actuators directly via Bluetooth 0x32/0x36 (3 kHz PCM) or USB-C 48 kHz Ch 3/4, or test classic/v2 rumble emulation.")
                            .font(.system(size: 12))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Button(store.activeAudioSource == .hapticsSynth ? "HD Synth Active" : "Activate HD Synth") {
                        store.activeAudioSource = .hapticsSynth
                        store.applySynthConfig()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(store.activeAudioSource == .hapticsSynth ? .green : .blue)
                }

                // Live L/R Voice Coil Oscilloscope
                HStack(spacing: 14) {
                    oscilloscopeCard(title: "LEFT ACTUATOR (GRIP L)", samples: store.telemetry.hapticScopeL, level: store.telemetry.hapticLevelL, color: .cyan)
                    oscilloscopeCard(title: "RIGHT ACTUATOR (GRIP R)", samples: store.telemetry.hapticScopeR, level: store.telemetry.hapticLevelR, color: .purple)
                }

                // Procedural HD Texture & Event Synthesizer
                GroupBox {
                    VStack(alignment: .leading, spacing: 12) {
                        Label("Procedural HD Haptics Texture Synthesizer", systemImage: "waveform.path.ecg")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundColor(.cyan)

                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 135))], spacing: 8) {
                            ForEach(synthModes, id: \.0) { mode in
                                Button {
                                    store.activeAudioSource = .hapticsSynth
                                    store.synthMode = mode.0
                                    store.applySynthConfig()
                                } label: {
                                    HStack(spacing: 6) {
                                        Image(systemName: mode.2)
                                        Text(mode.1).font(.system(size: 12, weight: .semibold))
                                    }
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 8)
                                    .background(store.synthMode == mode.0 && store.activeAudioSource == .hapticsSynth ? Color.cyan.opacity(0.28) : Color.white.opacity(0.06))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 8)
                                            .stroke(store.synthMode == mode.0 && store.activeAudioSource == .hapticsSynth ? Color.cyan : Color.clear, lineWidth: 1.5)
                                    )
                                    .cornerRadius(8)
                                }
                                .buttonStyle(.plain)
                            }
                        }

                        // Contextual parameters
                        synthParameterControls

                        // Independent Left / Right voice-coil gain
                        HStack(spacing: 16) {
                            sliderBlock("Left Coil Gain", value: $store.synthGainL, range: 0...2.0, format: "%.0f%%", scale: 100) {
                                store.applySynthConfig()
                            }
                            sliderBlock("Right Coil Gain", value: $store.synthGainR, range: 0...2.0, format: "%.0f%%", scale: 100) {
                                store.applySynthConfig()
                            }
                        }

                        Divider()

                        // One-shot tactile impacts
                        Text("One-Shot Tactile & Spatial Events")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundColor(.secondary)
                        HStack(spacing: 8) {
                            oneShotBtn("Left Tap", icon: "arrow.left.circle.fill", event: UInt8(DS_EVT_TOUCHPAD_CLICK), pan: -1.0, tint: .cyan)
                            oneShotBtn("Right Tap", icon: "arrow.right.circle.fill", event: UInt8(DS_EVT_TOUCHPAD_CLICK), pan: 1.0, tint: .purple)
                            oneShotBtn("Pistol Kick", icon: "flame.fill", event: UInt8(DS_EVT_PISTOL_SHOT), pan: 0.4, tint: .orange)
                            oneShotBtn("Shotgun Boom", icon: "bolt.fill", event: UInt8(DS_EVT_SHOTGUN_BLAST), pan: 0.0, tint: .red)
                            oneShotBtn("Explosion", icon: "burst.fill", event: UInt8(DS_EVT_IMPACT_BOOM), pan: 0.0, tint: .pink)
                            oneShotBtn("Vault Unlock", icon: "lock.open.fill", event: UInt8(DS_EVT_SAFE_VAULT_OPEN), pan: 0.0, tint: .green)
                        }
                    }
                    .padding(6)
                }

                // Classic / Enhanced v2 Rumble Emulation
                GroupBox {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Label("HID Rumble Emulation (Motor Left / Motor Right)", systemImage: "iphone.radiowaves.left.and.right")
                                .font(.system(size: 14, weight: .bold))
                                .foregroundColor(.orange)
                            Spacer()
                            Toggle("Rumble v2 (FW ≥ 0224)", isOn: $store.useRumbleV2)
                                .toggleStyle(.switch)
                                .onChange(of: store.useRumbleV2) { _, _ in store.applyRumble() }
                            Toggle("Haptic LPF", isOn: $store.hapticLPF)
                                .toggleStyle(.switch)
                                .onChange(of: store.hapticLPF) { _, _ in store.applyRumble() }
                        }

                        HStack(spacing: 16) {
                            VStack(alignment: .leading) {
                                HStack {
                                    Text("Low-Freq Motor (Left)").font(.system(size: 11))
                                    Spacer()
                                    Text("\(Int(store.rumbleLeft))").font(.system(size: 11, design: .monospaced))
                                }
                                Slider(value: $store.rumbleLeft, in: 0...255)
                                    .onChange(of: store.rumbleLeft) { _, _ in store.applyRumble() }
                            }
                            VStack(alignment: .leading) {
                                HStack {
                                    Text("High-Freq Motor (Right)").font(.system(size: 11))
                                    Spacer()
                                    Text("\(Int(store.rumbleRight))").font(.system(size: 11, design: .monospaced))
                                }
                                Slider(value: $store.rumbleRight, in: 0...255)
                                    .onChange(of: store.rumbleRight) { _, _ in store.applyRumble() }
                            }
                        }

                        HStack(spacing: 10) {
                            Button("Pulse Left (250ms)") { store.pulseRumble(left: 200, right: 0, durationMs: 250) }
                            Button("Pulse Right (250ms)") { store.pulseRumble(left: 0, right: 200, durationMs: 250) }
                            Button("Pulse Both (350ms)") { store.pulseRumble(left: 220, right: 220, durationMs: 350) }
                            Button("Stop Rumble") {
                                store.rumbleLeft = 0
                                store.rumbleRight = 0
                                store.applyRumble()
                            }
                            Spacer()
                            Text("Power: \(100 - Int(Double(store.hapticPowerReduction) * 12.5))%")
                                .font(.system(size: 11, design: .monospaced))
                            Stepper("", value: $store.hapticPowerReduction, in: 0...7)
                                .labelsHidden()
                                .onChange(of: store.hapticPowerReduction) { _, _ in store.applyRumble() }
                        }
                        .buttonStyle(.bordered)
                    }
                    .padding(6)
                }
            }
            .padding(20)
        }
    }

    @ViewBuilder
    private var synthParameterControls: some View {
        switch Int32(store.synthMode) {
        case DS_SYNTH_PURE_TONE:
            HStack(spacing: 16) {
                sliderBlock("Frequency (Hz)", value: $store.synthParam1, range: 25...400, format: "%.0f Hz", scale: 1) { store.applySynthConfig() }
                sliderBlock("Waveform (0=Sin 1=Tri 2=Sq)", value: $store.synthParam2, range: 0...2, format: "%.0f", scale: 1) { store.applySynthConfig() }
                sliderBlock("Speaker Audible Mix", value: $store.synthParam3, range: 0...1, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
            }
        case DS_SYNTH_FOOTSTEPS:
            HStack(spacing: 16) {
                sliderBlock("Step Tempo (BPM)", value: $store.synthParam1, range: 50...210, format: "%.0f BPM", scale: 1) { store.applySynthConfig() }
                sliderBlock("Surface (0=Grass 1=Gravel 2=Metal)", value: $store.synthParam2, range: 0...2, format: "%.0f", scale: 1) { store.applySynthConfig() }
            }
        case DS_SYNTH_RAIN:
            HStack(spacing: 16) {
                sliderBlock("Rain Density", value: $store.synthParam1, range: 0.1...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
                sliderBlock("Drop Intensity", value: $store.synthParam2, range: 0.2...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
            }
        case DS_SYNTH_TERRAIN:
            HStack(spacing: 16) {
                sliderBlock("Roughness", value: $store.synthParam1, range: 0.1...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
                sliderBlock("Speed", value: $store.synthParam2, range: 0.1...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
            }
        case DS_SYNTH_ENGINE:
            HStack(spacing: 16) {
                sliderBlock("Engine RPM", value: $store.synthParam1, range: 0.05...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
                sliderBlock("Growl / Load", value: $store.synthParam2, range: 0.1...1.0, format: "%.0f%%", scale: 100) { store.applySynthConfig() }
            }
        default:
            EmptyView()
        }
    }

    private func oneShotBtn(_ title: String, icon: String, event: UInt8, pan: Float, tint: Color) -> some View {
        Button {
            store.triggerOneShotHaptic(event, pan: pan)
        } label: {
            Label(title, systemImage: icon)
                .font(.system(size: 11, weight: .semibold))
        }
        .buttonStyle(.borderedProminent)
        .tint(tint)
        .controlSize(.small)
    }

    private func oscilloscopeCard(title: String, samples: [Float], level: Float, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title).font(.system(size: 10, weight: .bold, design: .monospaced)).foregroundColor(color)
                Spacer()
                Text(String(format: "%.0f%%", level * 100)).font(.system(size: 10, design: .monospaced)).foregroundColor(.secondary)
            }
            Canvas { ctx, size in
                let midY = size.height / 2
                var axis = Path()
                axis.move(to: CGPoint(x: 0, y: midY))
                axis.addLine(to: CGPoint(x: size.width, y: midY))
                ctx.stroke(axis, with: .color(.white.opacity(0.1)), lineWidth: 1)

                guard samples.count > 1 else { return }
                var wave = Path()
                let stepX = size.width / CGFloat(samples.count - 1)
                for (i, s) in samples.enumerated() {
                    let x = CGFloat(i) * stepX
                    let y = midY - CGFloat(max(-1, min(1, s))) * (size.height * 0.44)
                    if i == 0 { wave.move(to: CGPoint(x: x, y: y)) }
                    else { wave.addLine(to: CGPoint(x: x, y: y)) }
                }
                ctx.stroke(wave, with: .color(color), lineWidth: 2)
            }
            .frame(height: 68)
            .background(Color.black.opacity(0.4))
            .cornerRadius(8)
        }
        .padding(10)
        .background(Color.white.opacity(0.05))
        .cornerRadius(10)
    }

    private func sliderBlock(_ title: String, value: Binding<Float>, range: ClosedRange<Float>, format: String, scale: Float, onChange: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(title).font(.system(size: 11))
                Spacer()
                Text(String(format: format, value.wrappedValue * scale)).font(.system(size: 11, design: .monospaced)).foregroundColor(.cyan)
            }
            Slider(value: value, in: range)
                .onChange(of: value.wrappedValue) { _, _ in onChange() }
        }
    }
}
