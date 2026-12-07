import SwiftUI

/// Programmable RGB Lightbar, 5 Player Identification LEDs, Brightness & Mic Mute LED Lab.
struct LightingLabView: View {
    @EnvironmentObject var store: ControllerStore

    private let colorPresets: [(String, UInt8, UInt8, UInt8)] = [
        ("PS5 Blue", 0, 95, 255),
        ("Cyber Cyan", 0, 235, 255),
        ("Crimson", 255, 25, 45),
        ("Emerald", 15, 240, 110),
        ("Amber Gold", 255, 170, 0),
        ("Ultraviolet", 160, 40, 255),
        ("Pure White", 255, 255, 255),
        ("Off", 0, 0, 0)
    ]

    private let animations = ["Static", "Rainbow", "Breathing", "Trigger Reactive", "Audio Reactive"]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("Lighting & Indicator LEDs Lab")
                    .font(.system(size: 18, weight: .bold))

                // RGB Lightbar
                GroupBox {
                    VStack(alignment: .leading, spacing: 14) {
                        HStack {
                            Label("Programmable RGB Lightbar", systemImage: "lightbar.fill")
                                .font(.system(size: 14, weight: .bold))
                                .foregroundColor(.cyan)
                            Spacer()
                            RoundedRectangle(cornerRadius: 6)
                                .fill(Color(red: store.lightbarR / 255, green: store.lightbarG / 255, blue: store.lightbarB / 255))
                                .frame(width: 72, height: 18)
                                .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.white.opacity(0.3), lineWidth: 1))
                                .shadow(color: Color(red: store.lightbarR / 255, green: store.lightbarG / 255, blue: store.lightbarB / 255).opacity(0.8), radius: 8)
                        }

                        // Preset Swatches
                        HStack(spacing: 8) {
                            ForEach(colorPresets, id: \.0) { preset in
                                Button {
                                    store.lightbarAnim = "Static"
                                    store.setLightbarRGB(preset.1, preset.2, preset.3)
                                } label: {
                                    VStack(spacing: 4) {
                                        Circle()
                                            .fill(Color(red: Double(preset.1)/255, green: Double(preset.2)/255, blue: Double(preset.3)/255))
                                            .frame(width: 24, height: 24)
                                            .overlay(Circle().stroke(Color.white.opacity(0.25), lineWidth: 1))
                                        Text(preset.0).font(.system(size: 9))
                                    }
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 6)
                                    .background(Color.white.opacity(0.05))
                                    .cornerRadius(8)
                                }
                                .buttonStyle(.plain)
                            }
                        }

                        // Sliders + Picker
                        HStack(spacing: 16) {
                            VStack(spacing: 8) {
                                rgbSlider("R", value: $store.lightbarR, color: .red)
                                rgbSlider("G", value: $store.lightbarG, color: .green)
                                rgbSlider("B", value: $store.lightbarB, color: .blue)
                            }
                            ColorPicker("Picker", selection: $store.lightbarColor, supportsOpacity: false)
                                .labelsHidden()
                                .scaleEffect(1.5)
                                .padding(.horizontal, 12)
                                .onChange(of: store.lightbarColor) { _, newColor in
                                    if let ns = NSColor(newColor).usingColorSpace(.sRGB) {
                                        store.lightbarAnim = "Static"
                                        store.setLightbarRGB(
                                            UInt8(max(0, min(255, ns.redComponent * 255))),
                                            UInt8(max(0, min(255, ns.greenComponent * 255))),
                                            UInt8(max(0, min(255, ns.blueComponent * 255)))
                                        )
                                    }
                                }
                        }

                        // Game-Specific / Dynamic Lighting Effects
                        HStack(spacing: 10) {
                            Text("Effect Mode:").font(.system(size: 12, weight: .semibold))
                            Picker("Effect", selection: $store.lightbarAnim) {
                                ForEach(animations, id: \.self) { a in
                                    Text(a).tag(a)
                                }
                            }
                            .pickerStyle(.segmented)
                        }

                        HStack(spacing: 10) {
                            Button("Lightbar Setup Fade-Out (BT Unlock)") { store.sendLightbarFadeOut() }
                            Button("Release LEDs to Controller Firmware") { store.releaseLedsToFirmware() }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                    .padding(6)
                }

                // 5 Player Identification LEDs
                GroupBox {
                    VStack(alignment: .leading, spacing: 14) {
                        HStack {
                            Label("Player Identification LEDs (5 White Micro-LEDs)", systemImage: "ellipsis.rectangle.fill")
                                .font(.system(size: 14, weight: .bold))
                            Spacer()
                            Toggle("Instant Transition (0x20)", isOn: $store.playerLedsInstant)
                                .toggleStyle(.switch)
                                .controlSize(.small)
                                .onChange(of: store.playerLedsInstant) { _, _ in store.applyLighting() }
                        }

                        // Interactive 5 LED Dots
                        HStack(spacing: 22) {
                            Spacer()
                            ForEach(0..<5, id: \.self) { idx in
                                let isOn = (store.playerLedsMask & (1 << idx)) != 0
                                Button {
                                    store.playerLedsMask ^= UInt8(1 << idx)
                                    store.applyLighting()
                                } label: {
                                    VStack(spacing: 6) {
                                        RoundedRectangle(cornerRadius: 4)
                                            .fill(isOn ? Color.white : Color.white.opacity(0.12))
                                            .frame(width: 28, height: 10)
                                            .shadow(color: isOn ? .white : .clear, radius: 8)
                                        Text("LED \(idx + 1)")
                                            .font(.system(size: 9, design: .monospaced))
                                            .foregroundColor(isOn ? .white : .secondary)
                                    }
                                    .padding(10)
                                    .background(Color.black.opacity(0.35))
                                    .cornerRadius(8)
                                }
                                .buttonStyle(.plain)
                            }
                            Spacer()
                        }

                        HStack(spacing: 8) {
                            playerPreset("Off", mask: 0x00)
                            playerPreset("Player 1 (•)", mask: 0x04)
                            playerPreset("Player 2 (• •)", mask: 0x0A)
                            playerPreset("Player 3 (• • •)", mask: 0x15)
                            playerPreset("Player 4 (••••)", mask: 0x1B)
                            playerPreset("All 5", mask: 0x1F)
                            Spacer()
                            Picker("Brightness", selection: $store.ledBrightness) {
                                Text("High").tag(UInt8(0))
                                Text("Medium").tag(UInt8(1))
                                Text("Low").tag(UInt8(2))
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 210)
                            .onChange(of: store.ledBrightness) { _, _ in store.applyLighting() }
                        }
                    }
                    .padding(6)
                }

                // Microphone Mute Indicator LED
                GroupBox {
                    HStack {
                        Label("Microphone Mute Indicator LED (Orange)", systemImage: "mic.slash.circle.fill")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundColor(.orange)
                        Spacer()
                        Picker("Mute LED", selection: $store.muteLedMode) {
                            Text("Off (0x00)").tag(UInt8(0))
                            Text("Solid Orange (0x01)").tag(UInt8(1))
                            Text("Pulsing Orange (0x02)").tag(UInt8(2))
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 360)
                        .onChange(of: store.muteLedMode) { _, _ in store.applyLighting() }
                    }
                    .padding(6)
                }
            }
            .padding(20)
        }
    }

    private func rgbSlider(_ label: String, value: Binding<Double>, color: Color) -> some View {
        HStack {
            Text(label).font(.system(size: 11, weight: .bold, design: .monospaced)).foregroundColor(color).frame(width: 16)
            Slider(value: value, in: 0...255)
                .tint(color)
                .onChange(of: value.wrappedValue) { _, _ in
                    store.lightbarAnim = "Static"
                    store.applyLighting()
                }
            Text("\(Int(value.wrappedValue))")
                .font(.system(size: 11, design: .monospaced))
                .frame(width: 34, alignment: .trailing)
        }
    }

    private func playerPreset(_ title: String, mask: UInt8) -> some View {
        Button(title) {
            store.playerLedsMask = mask
            store.applyLighting()
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
    }
}
