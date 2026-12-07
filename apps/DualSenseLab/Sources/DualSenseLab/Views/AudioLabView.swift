import SwiftUI
import AppKit
import UniformTypeIdentifiers
import CDualSenseCore

/// Full Audio System Playground: Built-in Speaker, 3.5mm Stereo Headset Jack, Audio File -> Rumble-as-Subwoofer,
/// Built-in Dual-Mic Array & 3.5mm Mic Capture + Hardware DSP Routing (EC, NC, Beamforming, Preamp).
struct AudioLabView: View {
    @EnvironmentObject var store: ControllerStore

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("DualSense Audio System & Microphone Lab")
                            .font(.system(size: 18, weight: .bold))
                        Text("Stream directly to the built-in speaker or 3.5mm headset jack over BOTH Bluetooth (Opus 0x36/0x39 via AudioToolbox) and USB-C (4ch 48 kHz CoreAudio).")
                            .font(.system(size: 12))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    HStack(spacing: 8) {
                        jackBadge("Headphones", plugged: store.telemetry.input.headphone_plugged)
                        jackBadge("Headset Mic", plugged: store.telemetry.input.mic_plugged)
                    }
                }

                // Output Routing & Hardware Mixer
                GroupBox {
                    VStack(alignment: .leading, spacing: 12) {
                        Label("Hardware Output Path & Amplifier Mixer", systemImage: "speaker.wave.3.fill")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundColor(.mint)

                        Picker("Active Output", selection: $store.audioOutputMode) {
                            Text("Built-in Speaker (0x13 / Path 3)").tag(0)
                            Text("3.5mm Stereo Headphones (0x16 / Path 0)").tag(1)
                            Text("Headphones L + Speaker R (Path 2)").tag(2)
                        }
                        .pickerStyle(.segmented)
                        .onChange(of: store.audioOutputMode) { _, _ in store.applyAudioSettings() }

                        HStack(spacing: 18) {
                            VStack(alignment: .leading) {
                                HStack {
                                    Text("Speaker Volume (PS5 Safe 0x3D–0x64)").font(.system(size: 11))
                                    Spacer()
                                    Text("\(Int(store.speakerVolume))%").font(.system(size: 11, design: .monospaced)).foregroundColor(.mint)
                                }
                                Slider(value: $store.speakerVolume, in: 0...100)
                                    .onChange(of: store.speakerVolume) { _, _ in store.applyAudioSettings() }
                            }

                            VStack(alignment: .leading) {
                                HStack {
                                    Text("3.5mm Headphone Volume").font(.system(size: 11))
                                    Spacer()
                                    Text("\(Int(store.headphoneVolume))/127").font(.system(size: 11, design: .monospaced)).foregroundColor(.cyan)
                                }
                                Slider(value: $store.headphoneVolume, in: 0...127)
                                    .onChange(of: store.headphoneVolume) { _, _ in store.applyAudioSettings() }
                            }

                            VStack(alignment: .leading) {
                                HStack {
                                    Text("Speaker Preamp").font(.system(size: 11))
                                    Spacer()
                                    Text("+\(store.speakerPreampGain * 3) dB").font(.system(size: 11, design: .monospaced)).foregroundColor(.orange)
                                }
                                Slider(value: Binding(
                                    get: { Double(store.speakerPreampGain) },
                                    set: { store.speakerPreampGain = Int($0.rounded()); store.applyAudioSettings() }
                                ), in: 0...7, step: 1)
                            }
                        }

                        Divider().opacity(0.4)

                        // Bluetooth Low-Latency Buffer & Transport Tuning
                        HStack(spacing: 14) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Bluetooth Audio Buffer Watermark")
                                    .font(.system(size: 11, weight: .semibold))
                                Text("56–64 recommended for macOS 64 Hz BT poll interval (eliminates waves); 32 = minimum for 0x39. USB-C uses 2.6 ms 4ch PCM.")
                                    .font(.system(size: 10))
                                    .foregroundColor(.secondary)
                            }
                            Spacer()
                            Picker("BT Buffer", selection: $store.btBufferLength) {
                                Text("32").tag(32)
                                Text("48").tag(48)
                                Text("56 (Default)").tag(56)
                                Text("64").tag(64)
                                Text("80").tag(80)
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .frame(width: 340)
                        }
                    }
                    .padding(6)
                }

                // Test Tone + Audio File Player with Rumble-as-Subwoofer
                HStack(alignment: .top, spacing: 16) {
                    // Speaker Test Tone Card
                    GroupBox {
                        VStack(alignment: .leading, spacing: 10) {
                            Label("Speaker / Stereo Jack Test Tone", systemImage: "tuningfork")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.cyan)
                            HStack {
                                Text("Frequency: \(Int(store.testToneFreq)) Hz").font(.system(size: 11, design: .monospaced))
                                Slider(value: $store.testToneFreq, in: 180...2400)
                            }
                            HStack {
                                Text("Stereo Pan (L/R): \(String(format: "%+.1f", store.testTonePan))").font(.system(size: 11, design: .monospaced))
                                Slider(value: $store.testTonePan, in: -1...1)
                            }
                            HStack(spacing: 8) {
                                Button(store.testTonePlaying ? "Stop Tone" : "Play Clean Tone") {
                                    store.toggleTestTone()
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(store.testTonePlaying ? .red : .cyan)

                                Button("440 Hz") { store.testToneFreq = 440 }
                                Button("880 Hz") { store.testToneFreq = 880 }
                                Button("L") { store.testTonePan = -1 }
                                Button("C") { store.testTonePan = 0 }
                                Button("R") { store.testTonePan = 1 }
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                        .padding(6)
                    }

                    // Audio File Player + Audio-to-Haptics (Rumble as Subwoofer)
                    GroupBox {
                        VStack(alignment: .leading, spacing: 10) {
                            Label("Audio File Player + Audio-to-Haptics", systemImage: "music.note.list")
                                .font(.system(size: 13, weight: .bold))
                                .foregroundColor(.purple)

                            HStack {
                                Button("Choose Audio File (.wav/.mp3/.m4a)") {
                                    pickAudioFile()
                                }
                                .buttonStyle(.bordered)
                                if let name = store.loadedAudioFileName {
                                    Text(name)
                                        .font(.system(size: 11, design: .monospaced))
                                        .lineLimit(1)
                                        .foregroundColor(.mint)
                                }
                                Spacer()
                                Button(store.audioFilePlaying ? "Stop" : "Play") {
                                    store.toggleAudioFilePlayback()
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(store.audioFilePlaying ? .red : .purple)
                                .disabled(store.loadedAudioFileName == nil)
                            }

                            Toggle("Audio-Driven Haptics (Rumble-as-Subwoofer LPF)", isOn: $store.subEnabled)
                                .font(.system(size: 11, weight: .semibold))

                            if store.subEnabled {
                                HStack(spacing: 12) {
                                    VStack(alignment: .leading) {
                                        Text("LPF Cutoff: \(Int(store.subCutoffHz)) Hz").font(.system(size: 10, design: .monospaced))
                                        Slider(value: $store.subCutoffHz, in: 50...400)
                                    }
                                    VStack(alignment: .leading) {
                                        Text(String(format: "Sub Gain: %.1fx", store.subGain)).font(.system(size: 10, design: .monospaced))
                                        Slider(value: $store.subGain, in: 0.2...6.0)
                                    }
                                }
                            }
                        }
                        .padding(6)
                    }
                }

                // Microphone Array & Hardware DSP
                GroupBox {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Label("Integrated Dual-Mic Array & 3.5mm Mic", systemImage: "mic.fill")
                                .font(.system(size: 14, weight: .bold))
                                .foregroundColor(.orange)
                            Spacer()
                            Toggle("Mic Mute (Synced w/ Button)", isOn: $store.micMuted)
                                .toggleStyle(.switch)
                                .onChange(of: store.micMuted) { _, _ in store.applyAudioSettings() }
                        }

                        // Live Mic Waveform & Level
                        HStack(spacing: 12) {
                            Canvas { ctx, size in
                                let mid = size.height / 2
                                let samples = store.telemetry.micScope
                                guard samples.count > 1 else { return }
                                var path = Path()
                                let step = size.width / CGFloat(samples.count - 1)
                                for (i, s) in samples.enumerated() {
                                    let x = CGFloat(i) * step
                                    let y = mid - CGFloat(max(-1, min(1, s))) * (size.height * 0.45)
                                    if i == 0 { path.move(to: CGPoint(x: x, y: y)) }
                                    else { path.addLine(to: CGPoint(x: x, y: y)) }
                                }
                                ctx.stroke(path, with: .color(.orange), lineWidth: 2)
                            }
                            .frame(height: 54)
                            .background(Color.black.opacity(0.4))
                            .cornerRadius(8)

                            VStack(spacing: 6) {
                                Button(store.isRecordingMic ? "Stop Rec" : "Record Mic") {
                                    store.toggleMicRecording()
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(store.isRecordingMic ? .red : .orange)
                                .controlSize(.small)

                                Button(store.isPlayingMicClip ? "Playing..." : "Play on Speaker") {
                                    store.playRecordedMicClip()
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                                .disabled(!store.hasRecordedClip || store.isRecordingMic)
                            }
                        }

                        // Hardware Mic DSP Controls
                        HStack(spacing: 18) {
                            Picker("Mic Source", selection: $store.micSelect) {
                                Text("Auto").tag(0)
                                Text("Internal Array").tag(1)
                                Text("3.5mm Headset").tag(2)
                            }
                            .frame(width: 240)
                            .onChange(of: store.micSelect) { _, _ in store.applyAudioSettings() }

                            VStack(alignment: .leading) {
                                Text("Mic Gain: \(Int(store.micVolume))/64").font(.system(size: 10, design: .monospaced))
                                Slider(value: $store.micVolume, in: 0...64)
                                    .onChange(of: store.micVolume) { _, _ in store.applyAudioSettings() }
                            }
                        }

                        HStack(spacing: 18) {
                            Toggle("Echo Cancellation", isOn: $store.echoCancellation)
                                .onChange(of: store.echoCancellation) { _, _ in store.applyAudioSettings() }
                            Toggle("Noise Cancellation", isOn: $store.noiseCancellation)
                                .onChange(of: store.noiseCancellation) { _, _ in store.applyAudioSettings() }
                            Toggle("Mic Beamforming", isOn: $store.beamforming)
                                .onChange(of: store.beamforming) { _, _ in store.applyAudioSettings() }
                            Spacer()
                            Toggle("BT Opus Mic Duplex (0xD4)", isOn: $store.btMicDuplexEnabled)
                                .tint(.orange)
                                .help("Enables experimental Bluetooth 48kHz mono Opus microphone capture inside 0x31 packets (demuxed cleanly from gamepad input!).")
                                .onChange(of: store.btMicDuplexEnabled) { _, _ in store.applyAudioSettings() }
                        }
                        .font(.system(size: 11, weight: .medium))

                        if store.telemetry.btMicPacketsReceived > 0 {
                            Text("Bluetooth Mic Opus Frames Decoded: \(store.telemetry.btMicPacketsReceived)")
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundColor(.orange)
                        }
                    }
                    .padding(6)
                }
            }
            .padding(20)
        }
    }

    private func jackBadge(_ title: String, plugged: Bool) -> some View {
        HStack(spacing: 5) {
            Circle().fill(plugged ? Color.green : Color.gray.opacity(0.4)).frame(width: 7, height: 7)
            Text(title).font(.system(size: 11, weight: .semibold))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Color.white.opacity(0.06))
        .cornerRadius(6)
    }

    private func pickAudioFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio]
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            store.loadAudioFile(url: url)
        }
    }
}
