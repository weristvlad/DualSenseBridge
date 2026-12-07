import CDualSenseCore
import SwiftUI

/// Compact pure-Swift snapshot of marble HUD scalars (avoids placing large C fixed-array tuples inside SwiftUI Views).
private struct MarbleHudScalars: Equatable {
    let count: UInt32
    let materialRaw: UInt8
    let gravityX: Float
    let gravityY: Float
    let impactL: Float
    let impactR: Float
    let rolling: Float
    let totalCollisions: UInt32

    init(_ snap: DsMarbleSnapshot) {
        self.count = snap.count
        self.materialRaw = snap.material
        self.gravityX = snap.gravity_x
        self.gravityY = snap.gravity_y
        self.impactL = snap.impact_energy_l
        self.impactR = snap.impact_energy_r
        self.rolling = snap.rolling_energy
        self.totalCollisions = snap.total_collisions
    }
}

/// Sleek translucent glassmorphism HUD overlay card for live 3D Marble Chamber physics telemetry.
public struct MarbleChamberOverlay: View, Equatable {
    private let scalars: MarbleHudScalars?
    public var overrideMaterial: MarbleMaterial?
    public var visualState: HighSpeedVisualState?

    public static func == (lhs: MarbleChamberOverlay, rhs: MarbleChamberOverlay) -> Bool {
        lhs.scalars == rhs.scalars &&
            lhs.overrideMaterial == rhs.overrideMaterial &&
            lhs.visualState === rhs.visualState
    }

    public init(
        telemetry: LiveTelemetry,
        material: MarbleMaterial? = nil,
        visualState: HighSpeedVisualState? = nil
    ) {
        self.scalars = MarbleHudScalars(telemetry.marbles)
        self.overrideMaterial = material
        self.visualState = visualState
    }

    public init(visualState: HighSpeedVisualState, material: MarbleMaterial? = nil) {
        self.scalars = nil
        self.overrideMaterial = material
        self.visualState = visualState
    }

    public init(marbles: DsMarbleSnapshot, material: MarbleMaterial? = nil) {
        self.scalars = MarbleHudScalars(marbles)
        self.overrideMaterial = material
        self.visualState = nil
    }

    public var body: some View {
        Group {
            if let vs = visualState {
                TimelineView(.animation) { _ in
                    let snap = vs.withLock { MarbleHudScalars($0.marbles) }
                    cardContent(marbles: snap)
                }
            } else {
                let snap = scalars ?? MarbleHudScalars(DsMarbleSnapshot())
                cardContent(marbles: snap)
            }
        }
    }

    // MARK: - HUD Card Content

    private func cardContent(marbles: MarbleHudScalars) -> some View {
        let material = overrideMaterial ?? MarbleMaterial(rawValue: marbles.materialRaw) ?? .steel
        let impL = max(0.0, min(1.0, Double(marbles.impactL)))
        let impR = max(0.0, min(1.0, Double(marbles.impactR)))
        let roll = max(0.0, min(1.0, Double(marbles.rolling)))

        return VStack(alignment: .leading, spacing: 10) {
            // Compact one-line status header: active marble count & material
            HStack(spacing: 8) {
                Circle()
                    .fill(material.color)
                    .frame(width: 8, height: 8)
                    .shadow(color: material.color.opacity(0.7), radius: 4)

                Text("MARBLE CHAMBER")
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.72))

                Text("·")
                    .foregroundStyle(.white.opacity(0.35))

                Text("\(marbles.count) \(material.label)")
                    .font(.system(size: 11, weight: .semibold))
                    .monospacedDigit()
                    .foregroundStyle(.white.opacity(0.95))
                    .lineLimit(1)

                Spacer(minLength: 10)

                // Live Total Collision Counter
                HStack(spacing: 4) {
                    Image(systemName: "sparkle")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.amberGlow)
                    Text("\(marbles.totalCollisions)")
                        .font(.system(size: 11, weight: .bold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(.white)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(
                    Capsule()
                        .fill(Color.white.opacity(0.08))
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.12), lineWidth: 0.75))
                )
            }

            HStack(spacing: 14) {
                // Live 2D Gravity Vector Compass Ring
                GravityCompassRing(gx: marbles.gravityX, gy: marbles.gravityY)

                // Impact & Rolling Telemetry Meters
                VStack(alignment: .leading, spacing: 7) {
                    HStack(spacing: 10) {
                        energyMeter(
                            label: "L GRIP",
                            value: impL,
                            tintStart: Color(red: 0.0, green: 0.88, blue: 1.0),
                            tintEnd: Color(red: 1.0, green: 0.65, blue: 0.15)
                        )
                        energyMeter(
                            label: "R GRIP",
                            value: impR,
                            tintStart: Color(red: 0.0, green: 0.88, blue: 1.0),
                            tintEnd: Color(red: 1.0, green: 0.35, blue: 0.30)
                        )
                    }

                    // Rolling Energy Bar
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text("ROLLING ENERGY")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .foregroundStyle(.white.opacity(0.62))
                            Spacer()
                            Text(String(format: "%3.0f%%", roll * 100.0))
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .monospacedDigit()
                                .foregroundStyle(.cyan.opacity(0.92))
                        }

                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Capsule()
                                    .fill(Color.white.opacity(0.10))
                                Capsule()
                                    .fill(
                                        LinearGradient(
                                            colors: [
                                                Color(red: 0.15, green: 0.72, blue: 1.0),
                                                Color(red: 0.35, green: 0.96, blue: 0.82),
                                            ],
                                            startPoint: .leading,
                                            endPoint: .trailing
                                        )
                                    )
                                    .frame(width: max(3, geo.size.width * roll))
                                    .shadow(color: .cyan.opacity(roll * 0.6), radius: 4)
                            }
                        }
                        .frame(height: 6)
                    }
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(minWidth: 320, maxWidth: 380)
        .background(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .fill(.ultraThinMaterial)
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .fill(Color.black.opacity(0.32))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(
                            LinearGradient(
                                colors: [Color.white.opacity(0.24), Color.cyan.opacity(0.18), Color.white.opacity(0.08)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                            lineWidth: 1
                        )
                )
        )
        .shadow(color: .black.opacity(0.42), radius: 16, y: 6)
    }

    private func energyMeter(label: String, value: Double, tintStart: Color, tintEnd: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label)
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.65))
                Spacer()
                Text(String(format: "%3.0f%%", value * 100.0))
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(value > 0.45 ? tintEnd : .white.opacity(0.85))
            }

            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 3, style: .continuous)
                        .fill(Color.white.opacity(0.10))
                    RoundedRectangle(cornerRadius: 3, style: .continuous)
                        .fill(
                            LinearGradient(
                                colors: [tintStart, tintEnd],
                                startPoint: .leading,
                                endPoint: .trailing
                            )
                        )
                        .frame(width: value > 0.01 ? max(3, geo.size.width * value) : 0)
                        .shadow(color: tintEnd.opacity(value * 0.75), radius: 5)
                }
            }
            .frame(height: 7)
        }
    }
}

// MARK: - Live 2D Gravity Compass Ring

private struct GravityCompassRing: View {
    let gx: Float
    let gy: Float

    var body: some View {
        let clampedMag = min(1.0, Double(hypot(gx, gy)))
        let angle = atan2(-Double(gy), Double(gx)) // +gy (top) points UP (-Y in SwiftUI)
        let dx = cos(angle) * clampedMag
        let dy = sin(angle) * clampedMag

        VStack(spacing: 3) {
            ZStack {
                Circle()
                    .fill(Color.black.opacity(0.35))
                    .overlay(
                        Circle()
                            .strokeBorder(Color.white.opacity(0.18), lineWidth: 1)
                    )

                Circle()
                    .strokeBorder(Color.cyan.opacity(0.20), style: StrokeStyle(lineWidth: 0.75, dash: [2, 3]))
                    .padding(11)

                // Cardinal crosshairs
                Path { path in
                    path.move(to: CGPoint(x: 27, y: 4))
                    path.addLine(to: CGPoint(x: 27, y: 50))
                    path.move(to: CGPoint(x: 4, y: 27))
                    path.addLine(to: CGPoint(x: 50, y: 27))
                }
                .stroke(Color.white.opacity(0.14), lineWidth: 0.75)

                // Live vector arrow from center
                Path { path in
                    let c = CGPoint(x: 27, y: 27)
                    let tip = CGPoint(x: 27 + dx * 20, y: 27 + dy * 20)
                    path.move(to: c)
                    path.addLine(to: tip)
                }
                .stroke(Color.cyan, style: StrokeStyle(lineWidth: 2.0, lineCap: .round))

                // Plumb bob indicator dot
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [.white, .cyan],
                            center: .center,
                            startRadius: 0,
                            endRadius: 5
                        )
                    )
                    .frame(width: 8, height: 8)
                    .shadow(color: .cyan.opacity(0.9), radius: 5)
                    .offset(x: dx * 20, y: dy * 20)
            }
            .frame(width: 54, height: 54)

            Text(String(format: "G %.1f,%.1f", gx, gy))
                .font(.system(size: 8.5, weight: .semibold, design: .monospaced))
                .monospacedDigit()
                .foregroundStyle(.white.opacity(0.62))
        }
    }
}

private extension ShapeStyle where Self == Color {
    static var amberGlow: Color {
        Color(red: 1.0, green: 0.72, blue: 0.22)
    }
}
