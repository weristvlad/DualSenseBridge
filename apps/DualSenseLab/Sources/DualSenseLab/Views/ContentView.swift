import SwiftUI
import CDualSenseCore

struct ContentView: View {
    @EnvironmentObject var store: ControllerStore

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 225, ideal: 245, max: 270)
        } detail: {
            VStack(spacing: 0) {
                topStatusBar
                Divider().background(Color.white.opacity(0.08))
                ZStack {
                    LinearGradient(
                        colors: [
                            Color(red: 0.04, green: 0.05, blue: 0.09),
                            Color(red: 0.06, green: 0.07, blue: 0.13)
                        ],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                    .ignoresSafeArea()

                    activeTabView
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(
                            LinearGradient(
                                colors: [Color(red: 0.15, green: 0.55, blue: 1.0), Color(red: 0.45, green: 0.25, blue: 1.0)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                        .frame(width: 34, height: 34)
                    Image(systemName: "gamecontroller.fill")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundColor(.white)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text("DualSense Lab")
                        .font(.system(size: 15, weight: .bold))
                    Text("PS5 Hardware Showcase")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(.secondary)
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 14)
            .padding(.bottom, 6)

            List(LabTab.allCases, selection: $store.selectedTab) { tab in
                Label(tab.rawValue, systemImage: tab.icon)
                    .font(.system(size: 13, weight: .medium))
                    .padding(.vertical, 4)
                    .tag(tab)
            }
            .listStyle(.sidebar)

            Spacer(minLength: 0)

            // Compact bottom audio pipeline status card
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Circle()
                        .fill(store.telemetry.connected ? Color.green : Color.red)
                        .frame(width: 8, height: 8)
                    Text(store.telemetry.connected ? store.telemetry.transportName : "Waiting for DualSense...")
                        .font(.system(size: 11, weight: .semibold))
                        .lineLimit(1)
                }
                Text("Stream: \(store.activeAudioSource.rawValue)")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundColor(.secondary)
                HStack(spacing: 8) {
                    Toggle("2x Frame (0x39)", isOn: $store.btDoubleFrameMode)
                        .toggleStyle(.switch)
                        .controlSize(.mini)
                        .font(.system(size: 10))
                        .help("Recommended ON for macOS Bluetooth: 21.33ms double-frame 0x39 (smooth, zero warble). Off = 10.67ms single-frame 0x36.")
                }
                Toggle("Mac Mirror", isOn: $store.mirrorToMacAudio)
                    .toggleStyle(.switch)
                    .controlSize(.mini)
                    .font(.system(size: 10))
                    .help("Optionally mirror DualSense speaker audio to Mac output too.")
            }
            .padding(12)
            .background(Color.white.opacity(0.05))
            .cornerRadius(10)
            .padding(.horizontal, 12)
            .padding(.bottom, 12)
        }
    }

    private var topStatusBar: some View {
        HStack(spacing: 14) {
            // Connection badge
            HStack(spacing: 6) {
                Circle()
                    .fill(store.telemetry.connected ? Color(red: 0.15, green: 0.92, blue: 0.55) : Color.orange)
                    .frame(width: 9, height: 9)
                    .shadow(color: store.telemetry.connected ? .green.opacity(0.8) : .clear, radius: 5)
                Text(store.telemetry.productName)
                    .font(.system(size: 13, weight: .semibold))
                if store.telemetry.connected {
                    Text(store.telemetry.transportName)
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(
                            Int32(store.telemetry.transport) == DS_TRANSPORT_USB
                                ? Color.cyan.opacity(0.22)
                                : Color.blue.opacity(0.25)
                        )
                        .foregroundColor(Int32(store.telemetry.transport) == DS_TRANSPORT_USB ? .cyan : Color(red: 0.45, green: 0.78, blue: 1.0))
                        .clipShape(Capsule())
                }
            }

            Spacer()

            if store.telemetry.connected {
                // Live hardware metrics strip
                metricPill(icon: "speedometer", value: String(format: "%.0f Hz", store.telemetry.pollRateHz), color: .cyan)
                metricPill(
                    icon: "arrow.left.arrow.right",
                    value: store.telemetry.rttMs > 0 ? String(format: "%.1f ms", store.telemetry.rttMs) : "— ms",
                    color: .mint
                )
                metricPill(
                    icon: batteryIcon,
                    value: "\(store.telemetry.input.battery_percent)%",
                    color: store.telemetry.input.battery_percent > 20 ? .green : .red
                )
                if store.telemetry.input.headphone_plugged || store.telemetry.input.mic_plugged {
                    metricPill(icon: "headphones", value: "3.5mm", color: .purple)
                }
                if store.telemetry.input.mic_muted_hw || store.micMuted {
                    metricPill(icon: "mic.slash.fill", value: "Muted", color: .orange)
                }
                if store.telemetry.keepAlivePings > 0 {
                    metricPill(icon: "bolt.heart.fill", value: "Ping #\(store.telemetry.keepAlivePings)", color: .pink)
                }
            }

            Button {
                store.recenterIMU()
            } label: {
                Label("Recenter 3D", systemImage: "viewfinder")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            if store.telemetry.connected && Int32(store.telemetry.transport) == DS_TRANSPORT_BLUETOOTH {
                Button {
                    store.powerOffController()
                } label: {
                    Label("Power Off", systemImage: "power")
                        .font(.system(size: 11, weight: .semibold))
                }
                .buttonStyle(.bordered)
                .tint(.red)
                .controlSize(.small)
                .help("Quietly turn off Bluetooth DualSense via Feature Report 0x08 (CRC seed 0x53).")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color(red: 0.05, green: 0.06, blue: 0.10))
    }

    private var batteryIcon: String {
        if store.telemetry.input.charging_state == 0x1 {
            return "battery.100.bolt"
        }
        let pct = store.telemetry.input.battery_percent
        if pct >= 80 { return "battery.100" }
        if pct >= 55 { return "battery.75" }
        if pct >= 30 { return "battery.50" }
        return "battery.25"
    }

    private func metricPill(icon: String, value: String, color: Color) -> some View {
        HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.system(size: 10, weight: .bold))
                .foregroundColor(color)
            Text(value)
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Color.white.opacity(0.06))
        .cornerRadius(6)
    }

    @ViewBuilder
    private var activeTabView: some View {
        switch store.selectedTab {
        case .showcase3D:
            ShowcaseMarblesView()
        case .games:
            GamesArcadeView()
        case .triggerScenarios:
            ShowcaseTriggersView()
        case .triggerLab:
            TriggerLabView()
        case .hapticsLab:
            HapticsLabView()
        case .audioLab:
            AudioLabView()
        case .lightingLab:
            LightingLabView()
        case .hardwareLab:
            HardwareLabView()
        }
    }
}
