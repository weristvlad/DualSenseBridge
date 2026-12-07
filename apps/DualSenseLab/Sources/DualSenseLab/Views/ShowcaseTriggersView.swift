import SwiftUI
import CDualSenseCore

/// Interactive Adaptive Trigger Showcase featuring 3 distinct real-time PS5-style scenarios:
/// 1) Tactile Armory (Pistol, Shotgun, SMG, Bow with break detection, speaker SFX, recoil, muzzle flash)
/// 2) Supercar Cockpit (Hydraulic ABS Brake on L2 + Engine RPM Throttle on R2 + L1/R1 Paddle Shifters + Shift-Light RGB)
/// 3) Vault Safecracker (Playable tactile 10-zone lockpicking mini-game — feel the secret mechanical detent in R2!)
struct ShowcaseTriggersView: View {
    @EnvironmentObject var store: ControllerStore

    var body: some View {
        VStack(spacing: 16) {
            // Scenario selector bar
            HStack(spacing: 12) {
                ForEach(TriggerScenario.allCases) { scenario in
                    Button {
                        store.activateScenario(scenario)
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: scenario.icon)
                                .font(.system(size: 16, weight: .bold))
                            Text(scenario.rawValue)
                                .font(.system(size: 13, weight: .bold))
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                        .frame(maxWidth: .infinity)
                        .background(
                            store.activeScenario == scenario
                                ? LinearGradient(colors: [Color.blue, Color.purple], startPoint: .leading, endPoint: .trailing)
                                : LinearGradient(colors: [Color.white.opacity(0.06), Color.white.opacity(0.06)], startPoint: .leading, endPoint: .trailing)
                        )
                        .foregroundColor(.white)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 16)

            // Live dual trigger telemetry header
            HStack(spacing: 16) {
                liveTriggerGauge(
                    side: "L2 LEFT TRIGGER",
                    value: store.telemetry.input.l2,
                    stop: store.telemetry.input.l2_stop_location,
                    force: store.telemetry.input.l2_force_status,
                    effect: store.telemetry.input.l2_active_effect,
                    accent: .cyan
                )
                liveTriggerGauge(
                    side: "R2 RIGHT TRIGGER",
                    value: store.telemetry.input.r2,
                    stop: store.telemetry.input.r2_stop_location,
                    force: store.telemetry.input.r2_force_status,
                    effect: store.telemetry.input.r2_active_effect,
                    accent: .orange
                )
            }
            .padding(.horizontal, 20)

            // Scenario Stage
            ScrollView {
                Group {
                    switch store.activeScenario {
                    case .armory:
                        armoryStage
                    case .supercar:
                        supercarStage
                    case .safecracker:
                        safecrackerStage
                    }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 20)
            }
        }
        .onAppear {
            store.activateScenario(store.activeScenario)
        }
    }

    // MARK: - Scenario 1: Tactile Armory
    private var armoryStage: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text("TACTILE ARMORY — LIVE FIRING RANGE")
                        .font(.system(size: 16, weight: .black, design: .rounded))
                    Text("Squeeze L2 to aim (stabilizer tension) and pull R2 to feel each weapon's break wall, cycling kick, speaker gunshot, and RGB muzzle flash.")
                        .font(.system(size: 12))
                        .foregroundColor(.secondary)
                }
                Spacer()
                Button {
                    store.reloadWeapon()
                } label: {
                    Label("Reload (□)", systemImage: "arrow.triangle.2.circlepath")
                }
                .buttonStyle(.borderedProminent)
            }

            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 12) {
                ForEach(ArmoryWeapon.allCases) { weapon in
                    Button {
                        store.selectWeapon(weapon)
                    } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(weapon.rawValue)
                                    .font(.system(size: 15, weight: .bold))
                                Spacer()
                                if store.selectedWeapon == weapon {
                                    Text("EQUIPPED")
                                        .font(.system(size: 9, weight: .black, design: .monospaced))
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(Color.orange)
                                        .foregroundColor(.black)
                                        .clipShape(Capsule())
                                }
                            }
                            Text(weapon.subtitle)
                                .font(.system(size: 11))
                                .foregroundColor(.secondary)
                                .multilineTextAlignment(.leading)
                        }
                        .padding(14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .fill(store.selectedWeapon == weapon ? Color.orange.opacity(0.18) : Color.white.opacity(0.05))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .stroke(store.selectedWeapon == weapon ? Color.orange : Color.white.opacity(0.1), lineWidth: 1.5)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }

            // Live Firing Range Visual Readout
            ZStack {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(Color.black.opacity(0.5))
                    .overlay(
                        RoundedRectangle(cornerRadius: 16, style: .continuous)
                            .stroke(store.lastShotFlash > 0.1 ? Color.orange : Color.white.opacity(0.1), lineWidth: 2)
                    )
                    .frame(height: 170)

                HStack(spacing: 32) {
                    VStack(spacing: 6) {
                        Text("MAGAZINE")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundColor(.secondary)
                        Text("\(store.ammoCount)")
                            .font(.system(size: 48, weight: .black, design: .monospaced))
                            .foregroundColor(store.ammoCount > 0 ? .cyan : .red)
                        Text(store.ammoCount == 0 ? "PRESS □ TO RELOAD" : "PULL R2 TO FIRE")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundColor(store.ammoCount == 0 ? .red : .secondary)
                    }

                    // Visual recoil / muzzle flash ring
                    ZStack {
                        Circle()
                            .stroke(Color.white.opacity(0.15), lineWidth: 2)
                            .frame(width: 110, height: 110)
                        Circle()
                            .fill(
                                RadialGradient(
                                    colors: [.white, .orange, .clear],
                                    center: .center,
                                    startRadius: 2,
                                    endRadius: 55
                                )
                            )
                            .frame(width: 110, height: 110)
                            .opacity(store.lastShotFlash)
                            .scaleEffect(0.6 + store.lastShotFlash * 0.6)
                        Image(systemName: "scope")
                            .font(.system(size: 36, weight: .light))
                            .foregroundColor(store.telemetry.input.l2 > 80 ? .cyan : .white.opacity(0.6))
                            .scaleEffect(store.telemetry.input.l2 > 80 ? 0.85 : 1.0)
                    }

                    VStack(spacing: 6) {
                        Text("TOTAL SHOTS")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundColor(.secondary)
                        Text("\(store.shotsFired)")
                            .font(.system(size: 40, weight: .black, design: .monospaced))
                            .foregroundColor(.orange)
                        Text("L2 ADS: \(store.telemetry.input.l2 > 80 ? "LOCKED" : "HIP")")
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundColor(store.telemetry.input.l2 > 80 ? .cyan : .secondary)
                    }
                }
            }
        }
    }

    // MARK: - Scenario 2: Supercar Cockpit
    private var supercarStage: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("SUPERCAR COCKPIT — THROTTLE, HYDRAULIC ABS & PADDLE SHIFTERS")
                    .font(.system(size: 16, weight: .black, design: .rounded))
                Text("R2 = Progressive Throttle with live RPM Vibration • L2 = Hydraulic Brake Pedal that kicks into pulsing ABS chatter when slamming brakes at speed • L1/R1 = Downshift / Upshift with tactile clutch kick • Tilt controller to steer!")
                    .font(.system(size: 12))
                    .foregroundColor(.secondary)
            }

            HStack(spacing: 16) {
                // Tachometer & Speedometer
                VStack(spacing: 12) {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(String(format: "%.0f", store.carSpeedKmh))
                            .font(.system(size: 62, weight: .black, design: .monospaced))
                            .foregroundColor(.white)
                        Text("KM/H")
                            .font(.system(size: 14, weight: .bold, design: .monospaced))
                            .foregroundColor(.cyan)
                    }

                    // F1 Shift Light Bar
                    HStack(spacing: 5) {
                        ForEach(0..<12, id: \.self) { i in
                            let threshold = 1500.0 + Double(i) * (7500.0 / 12.0)
                            let lit = Double(store.carRpm) >= threshold
                            let color: Color = i < 5 ? .green : (i < 9 ? .yellow : .red)
                            RoundedRectangle(cornerRadius: 3)
                                .fill(lit ? color : Color.white.opacity(0.08))
                                .frame(height: 12)
                                .shadow(color: lit ? color : .clear, radius: 5)
                        }
                    }

                    HStack {
                        Text(String(format: "%.0f RPM", store.carRpm))
                            .font(.system(size: 15, weight: .bold, design: .monospaced))
                            .foregroundColor(store.carRpm > 7800 ? .red : .cyan)
                        Spacer()
                        Text("GEAR \(store.carGear)")
                            .font(.system(size: 15, weight: .black, design: .monospaced))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 3)
                            .background(Color.blue.opacity(0.3))
                            .cornerRadius(6)
                    }
                }
                .padding(18)
                .frame(maxWidth: .infinity)
                .background(Color.black.opacity(0.45))
                .cornerRadius(14)

                // Tilt Steering Wheel + ABS Indicator
                VStack(spacing: 14) {
                    ZStack {
                        Circle()
                            .stroke(Color.white.opacity(0.22), lineWidth: 10)
                            .frame(width: 112, height: 112)
                        Rectangle()
                            .fill(Color.cyan)
                            .frame(width: 100, height: 8)
                        Rectangle()
                            .fill(Color.orange)
                            .frame(width: 6, height: 16)
                            .offset(y: -50)
                    }
                    .rotationEffect(.degrees(Double(max(-65, min(65, -store.telemetry.imu.roll_deg * 1.4)))))

                    HStack(spacing: 10) {
                        statusChip(label: "ABS KICKBACK", active: store.carAbsActive, color: .red)
                        statusChip(label: "REDLINE", active: store.carRpm > 7800, color: .orange)
                    }
                }
                .padding(18)
                .frame(width: 240)
                .background(Color.black.opacity(0.45))
                .cornerRadius(14)
            }
        }
    }

    // MARK: - Scenario 3: Vault Safecracker
    private var safecrackerStage: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text("VAULT SAFECRACKER — TACTILE 10-ZONE LOCKPICKING")
                        .font(.system(size: 16, weight: .black, design: .rounded))
                    Text("Slowly squeeze R2 across zones 0–9. You will PHYSICALLY FEEL a hidden mechanical resistance notch at the secret tumbler zone (with metallic clicks through the speaker)! Hold inside the notch and press ✕ (Cross) or R1 to lock each pin.")
                        .font(.system(size: 12))
                        .foregroundColor(.secondary)
                }
                Spacer()
                Button {
                    store.resetSafecracker()
                } label: {
                    Label("New Vault Combo", systemImage: "arrow.clockwise")
                }
                .buttonStyle(.borderedProminent)
            }

            // 3 Tumbler Pins Status
            HStack(spacing: 14) {
                ForEach(0..<3, id: \.self) { idx in
                    let unlocked = idx < store.safePinIndex || store.safeUnlocked
                    let active = idx == store.safePinIndex && !store.safeUnlocked
                    VStack(spacing: 6) {
                        Image(systemName: unlocked ? "lock.open.fill" : "lock.fill")
                            .font(.system(size: 26))
                            .foregroundColor(unlocked ? .green : (active ? .orange : .secondary))
                        Text("PIN \(idx + 1)")
                            .font(.system(size: 11, weight: .bold, design: .monospaced))
                        Text(unlocked ? "ZONE \(store.safeCombo[idx])" : (active ? "FEEL R2..." : "LOCKED"))
                            .font(.system(size: 12, weight: .black, design: .monospaced))
                            .foregroundColor(unlocked ? .green : (active ? .cyan : .secondary))
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity)
                    .background(
                        RoundedRectangle(cornerRadius: 12)
                            .fill(unlocked ? Color.green.opacity(0.16) : (active ? Color.orange.opacity(0.14) : Color.white.opacity(0.05)))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 12)
                            .stroke(unlocked ? Color.green : (active ? Color.orange : Color.white.opacity(0.1)), lineWidth: 1.5)
                    )
                }
            }

            // 10-Zone Tactile Bar
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text(store.safeUnlocked ? "VAULT UNLOCKED! NICE TOUCH!" : "LIVE R2 ZONE PROBE: ZONE \(store.safeCurrentZone)")
                        .font(.system(size: 13, weight: .black, design: .monospaced))
                        .foregroundColor(store.safeUnlocked ? .green : (store.safeOnTarget ? .yellow : .cyan))
                    Spacer()
                    if !store.safeUnlocked && store.safeOnTarget {
                        Text("DETENT FELT — PRESS ✕ TO LOCK PIN!")
                            .font(.system(size: 11, weight: .black, design: .monospaced))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 4)
                            .background(Color.yellow)
                            .foregroundColor(.black)
                            .clipShape(Capsule())
                    }
                }

                HStack(spacing: 6) {
                    ForEach(0..<10, id: \.self) { z in
                        let isCurrent = z == store.safeCurrentZone
                        let isHot = isCurrent && store.safeOnTarget && !store.safeUnlocked
                        VStack(spacing: 4) {
                            RoundedRectangle(cornerRadius: 6)
                                .fill(isHot ? Color.yellow : (isCurrent ? Color.cyan : Color.white.opacity(0.08)))
                                .frame(height: 52)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6)
                                        .stroke(isCurrent ? Color.white : Color.clear, lineWidth: 2)
                                )
                            Text("\(z)")
                                .font(.system(size: 11, weight: .bold, design: .monospaced))
                                .foregroundColor(isCurrent ? .white : .secondary)
                        }
                    }
                }
            }
            .padding(16)
            .background(Color.black.opacity(0.45))
            .cornerRadius(14)
        }
    }

    private func liveTriggerGauge(side: String, value: UInt8, stop: UInt8, force: UInt8, effect: UInt8, accent: Color) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(side)
                    .font(.system(size: 11, weight: .black, design: .monospaced))
                    .foregroundColor(accent)
                Spacer()
                Text("Pull \(value)/255  •  HW Force: \(forceLabel(force))  •  Stop: \(stop)  •  FX: \(effect)")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundColor(.secondary)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 6).fill(Color.white.opacity(0.08))
                    RoundedRectangle(cornerRadius: 6)
                        .fill(force == 1 ? Color.orange : (force == 2 ? Color.red : accent))
                        .frame(width: geo.size.width * CGFloat(value) / 255.0)
                }
            }
            .frame(height: 12)
        }
        .padding(12)
        .background(Color.white.opacity(0.05))
        .cornerRadius(10)
    }

    private func forceLabel(_ f: UInt8) -> String {
        switch f {
        case 0: return "FREE"
        case 1: return "RESISTING"
        case 2: return "FIRED"
        default: return "\(f)"
        }
    }

    private func statusChip(label: String, active: Bool, color: Color) -> some View {
        Text(label)
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(active ? color : Color.white.opacity(0.08))
            .foregroundColor(active ? .black : .secondary)
            .clipShape(Capsule())
    }
}
