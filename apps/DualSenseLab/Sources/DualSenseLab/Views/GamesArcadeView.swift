import CDualSenseCore
import SwiftUI

/// Top-level PS5 DualSense Games Arcade hosting 6 playable hardware-showcase mini-games.
public struct GamesArcadeView: View {
    @EnvironmentObject var store: ControllerStore

    public init() {}

    public var body: some View {
        VStack(spacing: 0) {
            gameSelectorBar
            Divider().background(Color.white.opacity(0.08))

            ZStack {
                switch store.selectedGame {
                case .marbles:
                    MarblesArcadeGameView()
                case .airHockey:
                    AirHockeyGameView()
                case .starfighter:
                    StarfighterGameView()
                case .safecracker:
                    SafecrackerGameView()
                case .fishing:
                    FishingReelGameView()
                case .beatForge:
                    BeatForgeGameView()
                }
            }
            .id(store.selectedGame)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onDisappear {
            store.resetGameHardware()
        }
    }

    // MARK: - Top Horizontal Game Selector Bar

    private var gameSelectorBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                ForEach(ArcadeGame.allCases) { game in
                    gameCard(game)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
        }
        .background(Color(red: 0.045, green: 0.055, blue: 0.095))
    }

    private func gameCard(_ game: ArcadeGame) -> some View {
        let selected = store.selectedGame == game
        let accent = accentColor(for: game)

        return Button {
            guard store.selectedGame != game else { return }
            store.resetGameHardware()
            store.selectedGame = game
        } label: {
            HStack(alignment: .center, spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(
                            selected
                                ? LinearGradient(
                                    colors: [accent.opacity(0.95), accent.opacity(0.55)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                )
                                : LinearGradient(
                                    colors: [Color.white.opacity(0.08), Color.white.opacity(0.04)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                )
                        )
                        .frame(width: 34, height: 34)

                    Image(systemName: game.icon)
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(selected ? .black : accent)
                }

                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 5) {
                        Text(game.rawValue)
                            .font(.system(size: 12.5, weight: .bold, design: .rounded))
                            .foregroundStyle(.white)
                            .lineLimit(1)

                        if selected {
                            Circle()
                                .fill(accent)
                                .frame(width: 6, height: 6)
                                .shadow(color: accent, radius: 4)
                        }
                    }

                    Text(game.featuresBadge)
                        .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(selected ? accent.opacity(0.95) : .white.opacity(0.54))
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 9)
            .frame(minWidth: 192, maxWidth: 235, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(
                        selected
                            ? accent.opacity(0.14)
                            : Color.white.opacity(0.045)
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(
                        selected
                            ? LinearGradient(
                                colors: [accent.opacity(0.95), accent.opacity(0.42)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                            : LinearGradient(
                                colors: [Color.white.opacity(0.10), Color.white.opacity(0.05)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                        lineWidth: selected ? 1.5 : 1.0
                    )
            )
            .shadow(color: selected ? accent.opacity(0.28) : .clear, radius: 10, y: 2)
        }
        .buttonStyle(.plain)
    }

    private func accentColor(for game: ArcadeGame) -> Color {
        switch game {
        case .marbles: return Color(red: 0.15, green: 0.88, blue: 1.0)
        case .airHockey: return Color(red: 0.18, green: 0.95, blue: 0.78)
        case .starfighter: return Color(red: 0.66, green: 0.44, blue: 1.0)
        case .safecracker: return Color(red: 1.0, green: 0.74, blue: 0.22)
        case .fishing: return Color(red: 0.20, green: 0.78, blue: 1.0)
        case .beatForge: return Color(red: 1.0, green: 0.30, blue: 0.76)
        }
    }
}

// MARK: - Game #1: Marbles Chamber (Interactive 2D Top-Down Glass Physics Stage)

/// Non-published trail & collision-ring buffer updated cleanly during `TimelineView` renders.
@MainActor
private final class MarblesCanvasTracker: ObservableObject {
    struct CollisionRing {
        let x: Float
        let y: Float
        let born: TimeInterval
        let accent: Bool
        let startRadius: Float
    }

    var trails: [[CGPoint]] = Array(repeating: [], count: Int(DS_MAX_MARBLES))
    var prevFlashes: [Float] = Array(repeating: 0, count: Int(DS_MAX_MARBLES))
    var rings: [CollisionRing] = []
    var lastSampleTime: TimeInterval = 0

    func reset() {
        for i in 0..<trails.count {
            trails[i].removeAll(keepingCapacity: true)
            prevFlashes[i] = 0
        }
        rings.removeAll(keepingCapacity: true)
        lastSampleTime = 0
    }

    func record(snapshot: DsMarbleSnapshot, now: TimeInterval) {
        let shouldSampleTrail = (now - lastSampleTime) >= (1.0 / 90.0)
        if shouldSampleTrail {
            lastSampleTime = now
        }

        let activeCount = min(Int(snapshot.count), Int(DS_MAX_MARBLES))
        withUnsafeBytes(of: snapshot.bodies) { rawBuf in
            let bodies = rawBuf.bindMemory(to: DsMarbleBody.self)
            for i in 0..<activeCount {
                let b = bodies[i]
                if shouldSampleTrail {
                    let pt = CGPoint(x: CGFloat(b.x), y: CGFloat(b.y))
                    trails[i].append(pt)
                    if trails[i].count > 14 {
                        trails[i].removeFirst(trails[i].count - 14)
                    }
                }
                if b.flash > prevFlashes[i] + 0.16 && b.flash > 0.22 {
                    rings.append(
                        CollisionRing(
                            x: b.x,
                            y: b.y,
                            born: now,
                            accent: b.x < 0,
                            startRadius: b.radius
                        )
                    )
                    if rings.count > 28 {
                        rings.removeFirst(rings.count - 28)
                    }
                }
                prevFlashes[i] = b.flash
            }
            for i in activeCount..<Int(DS_MAX_MARBLES) {
                if !trails[i].isEmpty {
                    trails[i].removeAll(keepingCapacity: true)
                }
                prevFlashes[i] = 0
            }
        }

        rings.removeAll { (now - $0.born) > 0.42 }
    }
}

private struct MarblesArcadeGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var tracker = MarblesCanvasTracker()

    var body: some View {
        VStack(spacing: 12) {
            // Big interactive top-down glass chamber Canvas
            TimelineView(.animation) { timeline in
                let now = timeline.date.timeIntervalSinceReferenceDate
                let snap = store.visualState.withLock { $0.marbles }
                let _ = tracker.record(snapshot: snap, now: now)

                Canvas { ctx, size in
                    drawChamberScene(in: &ctx, size: size, snap: snap, now: now)
                }
                .background(Color(red: 0.025, green: 0.032, blue: 0.060))
                .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .strokeBorder(
                            LinearGradient(
                                colors: [Color.cyan.opacity(0.35), Color.white.opacity(0.10), Color.purple.opacity(0.28)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                            lineWidth: 1.25
                        )
                )
                .contentShape(Rectangle())
                .onTapGesture {
                    store.shakeMarbles()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .shadow(color: .black.opacity(0.45), radius: 18, y: 6)

            // Compact controls strip below
            controlsPanel
        }
        .padding(16)
        .onAppear {
            store.enterGameAudioMode(useMarbles: true)
            store.applyMarbleConfig()
            store.setGameLightbar(r: 0, g: 185, b: 255)
            store.setGamePlayerLeds(0x04)
        }
        .onDisappear {
            tracker.reset()
        }
    }

    // MARK: - Compact Controls Bar

    private var controlsPanel: some View {
        VStack(spacing: 10) {
            HStack(spacing: 12) {
                Picker("Material", selection: $store.marbleMaterial) {
                    ForEach(MarbleMaterial.allCases) { mat in
                        Text(mat.label).tag(mat)
                    }
                }
                .pickerStyle(.segmented)
                .onChange(of: store.marbleMaterial) { _, _ in
                    store.applyMarbleConfig()
                }

                Button {
                    store.recenterIMU()
                } label: {
                    Label("Recenter IMU", systemImage: "viewfinder")
                        .font(.system(size: 11.5, weight: .semibold))
                }
                .buttonStyle(.bordered)
                .controlSize(.regular)

                Button {
                    store.shakeMarbles()
                } label: {
                    Label("Shake Chamber", systemImage: "sparkles")
                        .font(.system(size: 11.5, weight: .bold))
                }
                .buttonStyle(.borderedProminent)
                .tint(.cyan)
                .foregroundStyle(.black)
                .controlSize(.regular)
            }

            HStack(spacing: 16) {
                compactSlider(
                    title: "Marbles",
                    valueText: "\(store.marbleCount)",
                    accent: .cyan
                ) {
                    Slider(
                        value: Binding(
                            get: { Double(store.marbleCount) },
                            set: {
                                store.marbleCount = Int($0.rounded())
                                store.applyMarbleConfig()
                            }
                        ),
                        in: 1...24,
                        step: 1
                    )
                    .tint(.cyan)
                }

                compactSlider(
                    title: "Bounciness",
                    valueText: String(format: "%.0f%%", store.marbleBounciness * 100),
                    accent: .mint
                ) {
                    Slider(value: $store.marbleBounciness, in: 0.20...0.95)
                        .tint(.mint)
                        .onChange(of: store.marbleBounciness) { _, _ in
                            store.applyMarbleConfig()
                        }
                }

                compactSlider(
                    title: "Haptics Gain",
                    valueText: String(format: "%.0f%%", store.marbleHapticGain * 100),
                    accent: .purple
                ) {
                    Slider(value: $store.marbleHapticGain, in: 0.0...2.2)
                        .tint(.purple)
                        .onChange(of: store.marbleHapticGain) { _, _ in
                            store.applyMarbleConfig()
                        }
                }

                compactSlider(
                    title: "Speaker Gain",
                    valueText: String(format: "%.0f%%", store.marbleSpeakerGain * 100),
                    accent: .orange
                ) {
                    Slider(value: $store.marbleSpeakerGain, in: 0.0...1.8)
                        .tint(.orange)
                        .onChange(of: store.marbleSpeakerGain) { _, _ in
                            store.applyMarbleConfig()
                        }
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(Color.white.opacity(0.045))
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(Color.white.opacity(0.10), lineWidth: 1)
                )
        )
    }

    private func compactSlider<S: View>(
        title: String,
        valueText: String,
        accent: Color,
        @ViewBuilder slider: () -> S
    ) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.76))
                Spacer()
                Text(valueText)
                    .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(accent)
            }
            slider()
        }
        .frame(maxWidth: .infinity)
    }

    // MARK: - Top-Down Glass Chamber Canvas Renderer

    private func drawChamberScene(
        in ctx: inout GraphicsContext,
        size: CGSize,
        snap: DsMarbleSnapshot,
        now: TimeInterval
    ) {
        let material = MarbleMaterial(rawValue: snap.material) ?? store.marbleMaterial

        // Studio backdrop radial vignette
        let bgRect = CGRect(origin: .zero, size: size)
        ctx.fill(
            Path(bgRect),
            with: .radialGradient(
                Gradient(colors: [
                    Color(red: 0.055, green: 0.085, blue: 0.145),
                    Color(red: 0.020, green: 0.025, blue: 0.048),
                ]),
                center: CGPoint(x: size.width * 0.5, y: size.height * 0.48),
                startRadius: 20,
                endRadius: max(size.width, size.height) * 0.72
            )
        )

        // Exact aspect fit for Rust CHAMBER_HALF_W = 1.0, CHAMBER_HALF_H = 0.72, CORNER_RADIUS = 0.22
        let padX: CGFloat = 56
        let padY: CGFloat = 46
        let scale = max(40, min((size.width - padX * 2) / 2.0, (size.height - padY * 2) / 1.44))
        let chamberW = 2.0 * scale
        let chamberH = 1.44 * scale
        let chamberRect = CGRect(
            x: (size.width - chamberW) * 0.5,
            y: (size.height - chamberH) * 0.5 + 8,
            width: chamberW,
            height: chamberH
        )
        let cornerR = 0.22 * scale
        let chamberPath = RoundedRectangle(cornerRadius: cornerR, style: .continuous).path(in: chamberRect)

        // Outer glass ambient drop shadow
        ctx.drawLayer { layer in
            layer.addFilter(.shadow(color: .cyan.opacity(0.14), radius: 22, x: 0, y: 0))
            layer.fill(chamberPath, with: .color(Color(red: 0.03, green: 0.045, blue: 0.08)))
        }

        // Recessed glass tray interior + grid + gravity + trails + rings + marbles (clipped to rounded chamber)
        ctx.drawLayer { tray in
            tray.clip(to: chamberPath)

            tray.fill(
                chamberPath,
                with: .linearGradient(
                    Gradient(colors: [
                        Color(red: 0.055, green: 0.075, blue: 0.125),
                        Color(red: 0.028, green: 0.036, blue: 0.068),
                    ]),
                    startPoint: CGPoint(x: chamberRect.minX, y: chamberRect.minY),
                    endPoint: CGPoint(x: chamberRect.maxX, y: chamberRect.maxY)
                )
            )

            // Precision blueprint chamber grid
            let cols = 10
            let rows = 7
            var grid = Path()
            for c in 1..<cols {
                let x = chamberRect.minX + chamberRect.width * CGFloat(c) / CGFloat(cols)
                grid.move(to: CGPoint(x: x, y: chamberRect.minY))
                grid.addLine(to: CGPoint(x: x, y: chamberRect.maxY))
            }
            for r in 1..<rows {
                let y = chamberRect.minY + chamberRect.height * CGFloat(r) / CGFloat(rows)
                grid.move(to: CGPoint(x: chamberRect.minX, y: y))
                grid.addLine(to: CGPoint(x: chamberRect.maxX, y: y))
            }
            tray.stroke(grid, with: .color(.white.opacity(0.055)), lineWidth: 0.75)

            // Center calibration rings
            let center = CGPoint(x: chamberRect.midX, y: chamberRect.midY)
            for ringR in [scale * 0.22, scale * 0.45] {
                let rr = CGRect(x: center.x - ringR, y: center.y - ringR, width: ringR * 2, height: ringR * 2)
                tray.stroke(
                    Path(ellipseIn: rr),
                    with: .color(Color.cyan.opacity(0.11)),
                    style: StrokeStyle(lineWidth: 1.0, dash: [4, 5])
                )
            }

            // Left & Right Palm Wall Impact Glows
            let impL = max(0.0, min(1.0, Double(snap.impact_energy_l)))
            let impR = max(0.0, min(1.0, Double(snap.impact_energy_r)))
            if impL > 0.01 {
                let leftCenter = CGPoint(x: chamberRect.minX, y: chamberRect.midY)
                let rad = scale * (0.55 + 0.55 * CGFloat(impL))
                tray.fill(
                    Path(ellipseIn: CGRect(x: leftCenter.x - rad, y: leftCenter.y - rad, width: rad * 2, height: rad * 2)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 0.10, green: 0.92, blue: 1.0).opacity(0.42 * impL),
                            Color(red: 1.0, green: 0.65, blue: 0.15).opacity(0.18 * impL),
                            .clear,
                        ]),
                        center: leftCenter,
                        startRadius: 2,
                        endRadius: rad
                    )
                )
            }
            if impR > 0.01 {
                let rightCenter = CGPoint(x: chamberRect.maxX, y: chamberRect.midY)
                let rad = scale * (0.55 + 0.55 * CGFloat(impR))
                tray.fill(
                    Path(ellipseIn: CGRect(x: rightCenter.x - rad, y: rightCenter.y - rad, width: rad * 2, height: rad * 2)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 0.85, green: 0.35, blue: 1.0).opacity(0.42 * impR),
                            Color(red: 1.0, green: 0.35, blue: 0.30).opacity(0.18 * impR),
                            .clear,
                        ]),
                        center: rightCenter,
                        startRadius: 2,
                        endRadius: rad
                    )
                )
            }

            // Gravity Vector Arrow inside chamber
            drawGravityVector(in: &tray, center: center, scale: scale, gx: snap.gravity_x, gy: snap.gravity_y)

            // Motion trails
            let activeCount = min(Int(snap.count), Int(DS_MAX_MARBLES))
            let trailColor = materialAccentColor(material)
            for i in 0..<activeCount {
                let pts = tracker.trails[i]
                guard pts.count >= 2 else { continue }
                for k in 1..<pts.count {
                    let frac = CGFloat(k) / CGFloat(pts.count)
                    let p0 = CGPoint(x: chamberRect.midX + pts[k - 1].x * scale, y: chamberRect.midY - pts[k - 1].y * scale)
                    let p1 = CGPoint(x: chamberRect.midX + pts[k].x * scale, y: chamberRect.midY - pts[k].y * scale)
                    var seg = Path()
                    seg.move(to: p0)
                    seg.addLine(to: p1)
                    tray.stroke(
                        seg,
                        with: .color(trailColor.opacity(0.28 * Double(frac * frac))),
                        style: StrokeStyle(lineWidth: max(1.5, scale * 0.08 * frac), lineCap: .round)
                    )
                }
            }

            // Expanding collision shock rings
            for ring in tracker.rings {
                let age = max(0.0, now - ring.born)
                let t = min(1.0, age / 0.42)
                let rc = CGPoint(x: chamberRect.midX + CGFloat(ring.x) * scale, y: chamberRect.midY - CGFloat(ring.y) * scale)
                let rr = CGFloat(ring.startRadius) * scale + CGFloat(t) * scale * 0.30
                let ringColor = ring.accent
                    ? Color(red: 0.20, green: 0.95, blue: 1.0)
                    : Color(red: 1.0, green: 0.72, blue: 0.24)
                tray.stroke(
                    Path(ellipseIn: CGRect(x: rc.x - rr, y: rc.y - rr, width: rr * 2, height: rr * 2)),
                    with: .color(ringColor.opacity((1.0 - t) * 0.85)),
                    lineWidth: max(1.0, 3.0 * CGFloat(1.0 - t))
                )
            }

            // Render every active marble body
            withUnsafeBytes(of: snap.bodies) { rawBuf in
                let bodies = rawBuf.bindMemory(to: DsMarbleBody.self)
                for i in 0..<activeCount {
                    drawMarble(
                        in: &tray,
                        body: bodies[i],
                        material: material,
                        chamberCenter: center,
                        scale: scale
                    )
                }
            }

            // Specular glass sheen diagonal highlight
            var sheen = Path()
            sheen.move(to: CGPoint(x: chamberRect.minX, y: chamberRect.minY + chamberRect.height * 0.25))
            sheen.addLine(to: CGPoint(x: chamberRect.minX + chamberRect.width * 0.36, y: chamberRect.minY))
            sheen.addLine(to: CGPoint(x: chamberRect.minX + chamberRect.width * 0.58, y: chamberRect.minY))
            sheen.addLine(to: CGPoint(x: chamberRect.minX, y: chamberRect.minY + chamberRect.height * 0.46))
            sheen.closeSubpath()
            tray.fill(sheen, with: .color(.white.opacity(0.032)))
        }

        // Crisp glowing glass bevel + L/R wall impact edge bars
        ctx.stroke(chamberPath, with: .color(.white.opacity(0.18)), lineWidth: 1.6)
        drawWallImpactBar(
            in: &ctx,
            x: chamberRect.minX - 10,
            midY: chamberRect.midY,
            height: chamberRect.height * 0.56,
            energy: CGFloat(snap.impact_energy_l),
            color: Color(red: 0.10, green: 0.92, blue: 1.0),
            label: "L PALM"
        )
        drawWallImpactBar(
            in: &ctx,
            x: chamberRect.maxX + 10,
            midY: chamberRect.midY,
            height: chamberRect.height * 0.56,
            energy: CGFloat(snap.impact_energy_r),
            color: Color(red: 0.82, green: 0.42, blue: 1.0),
            label: "R PALM"
        )

        // Top HUD Strip inside Canvas (60-120 FPS pure visualState read)
        drawTopHud(in: &ctx, size: size, snap: snap, material: material)
    }

    private func drawGravityVector(
        in ctx: inout GraphicsContext,
        center: CGPoint,
        scale: CGFloat,
        gx: Float,
        gy: Float
    ) {
        let mag = min(1.0, CGFloat(hypot(gx, gy)))
        let angle = atan2(-CGFloat(gy), CGFloat(gx))
        let len = max(14, scale * 0.34 * mag)
        let tip = CGPoint(x: center.x + cos(angle) * len, y: center.y + sin(angle) * len)

        if mag > 0.04 {
            var shaft = Path()
            shaft.move(to: center)
            shaft.addLine(to: tip)
            ctx.stroke(
                shaft,
                with: .color(Color.cyan.opacity(0.55)),
                style: StrokeStyle(lineWidth: 2.4, lineCap: .round)
            )

            let headSize: CGFloat = 7.5
            let a1 = angle + .pi * 0.78
            let a2 = angle - .pi * 0.78
            var head = Path()
            head.move(to: tip)
            head.addLine(to: CGPoint(x: tip.x + cos(a1) * headSize, y: tip.y + sin(a1) * headSize))
            head.move(to: tip)
            head.addLine(to: CGPoint(x: tip.x + cos(a2) * headSize, y: tip.y + sin(a2) * headSize))
            ctx.stroke(head, with: .color(Color.cyan.opacity(0.85)), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
        }

        let dotRect = CGRect(x: center.x - 3.5, y: center.y - 3.5, width: 7, height: 7)
        ctx.fill(Path(ellipseIn: dotRect), with: .color(.cyan.opacity(0.65)))
    }

    private func drawMarble(
        in ctx: inout GraphicsContext,
        body: DsMarbleBody,
        material: MarbleMaterial,
        chamberCenter: CGPoint,
        scale: CGFloat
    ) {
        let cx = chamberCenter.x + CGFloat(body.x) * scale
        let cy = chamberCenter.y - CGFloat(body.y) * scale
        let r = max(7.0, CGFloat(body.radius) * scale)
        let rect = CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)
        let flash = Double(max(0, min(1, body.flash)))
        let spin = CGFloat(body.spin)

        // Impact spark halo
        if flash > 0.03 {
            let haloR = r * (1.35 + CGFloat(flash) * 0.65)
            let haloRect = CGRect(x: cx - haloR, y: cy - haloR, width: haloR * 2, height: haloR * 2)
            ctx.fill(
                Path(ellipseIn: haloRect),
                with: .radialGradient(
                    Gradient(colors: [
                        Color(red: 1.0, green: 0.88, blue: 0.45).opacity(0.85 * flash),
                        Color.cyan.opacity(0.45 * flash),
                        .clear,
                    ]),
                    center: CGPoint(x: cx, y: cy),
                    startRadius: r * 0.5,
                    endRadius: haloR
                )
            )
        }

        // Glass floor contact shadow
        let shadowRect = rect.offsetBy(dx: r * 0.16, dy: r * 0.24)
        ctx.fill(Path(ellipseIn: shadowRect), with: .color(.black.opacity(0.48)))

        let spherePath = Path(ellipseIn: rect)
        let highlightCenter = CGPoint(x: cx - r * 0.34, y: cy - r * 0.34)

        switch material {
        case .steel:
            ctx.fill(
                spherePath,
                with: .radialGradient(
                    Gradient(colors: [
                        .white,
                        Color(red: 0.82, green: 0.89, blue: 0.96),
                        Color(red: 0.44, green: 0.52, blue: 0.64),
                        Color(red: 0.16, green: 0.20, blue: 0.28),
                    ]),
                    center: highlightCenter,
                    startRadius: 0,
                    endRadius: r * 1.45
                )
            )
            // Subtle horizon reflection rotated by spin
            let rx = cx + cos(spin) * r * 0.32
            let ry = cy + sin(spin) * r * 0.32
            let glint = CGRect(x: rx - r * 0.18, y: ry - r * 0.18, width: r * 0.36, height: r * 0.36)
            ctx.fill(Path(ellipseIn: glint), with: .color(.cyan.opacity(0.28)))

        case .glass:
            ctx.fill(
                spherePath,
                with: .radialGradient(
                    Gradient(colors: [
                        Color(red: 0.72, green: 0.98, blue: 1.0).opacity(0.90),
                        Color(red: 0.12, green: 0.62, blue: 0.88).opacity(0.75),
                        Color(red: 0.04, green: 0.22, blue: 0.44).opacity(0.92),
                    ]),
                    center: CGPoint(x: cx + r * 0.2, y: cy + r * 0.2),
                    startRadius: r * 0.1,
                    endRadius: r * 1.35
                )
            )
            // Internal glass swirl
            let sx = cx + cos(spin * 1.2) * r * 0.26
            let sy = cy + sin(spin * 1.2) * r * 0.26
            let swirlRect = CGRect(x: sx - r * 0.34, y: sy - r * 0.18, width: r * 0.68, height: r * 0.36)
            ctx.fill(Path(ellipseIn: swirlRect), with: .color(.white.opacity(0.32)))
            ctx.stroke(spherePath, with: .color(Color(red: 0.55, green: 0.96, blue: 1.0).opacity(0.88)), lineWidth: 1.4)

        case .tungsten:
            ctx.fill(
                spherePath,
                with: .radialGradient(
                    Gradient(colors: [
                        Color(red: 0.66, green: 0.69, blue: 0.78),
                        Color(red: 0.35, green: 0.37, blue: 0.44),
                        Color(red: 0.13, green: 0.14, blue: 0.18),
                    ]),
                    center: highlightCenter,
                    startRadius: 0,
                    endRadius: r * 1.42
                )
            )
            // Brushed tungsten band
            let bandOffset = sin(spin) * r * 0.36
            var band = Path()
            band.move(to: CGPoint(x: cx - r * 0.65, y: cy + bandOffset - r * 0.15))
            band.addLine(to: CGPoint(x: cx + r * 0.65, y: cy + bandOffset + r * 0.15))
            ctx.stroke(band, with: .color(.white.opacity(0.20)), style: StrokeStyle(lineWidth: max(1.5, r * 0.18), lineCap: .round))

        case .wood:
            ctx.fill(
                spherePath,
                with: .radialGradient(
                    Gradient(colors: [
                        Color(red: 0.94, green: 0.72, blue: 0.44),
                        Color(red: 0.68, green: 0.39, blue: 0.16),
                        Color(red: 0.29, green: 0.15, blue: 0.05),
                    ]),
                    center: highlightCenter,
                    startRadius: 0,
                    endRadius: r * 1.42
                )
            )
            // Wood grain rings rotated by spin
            let gx = cx + cos(spin) * r * 0.22
            let gy = cy + sin(spin) * r * 0.22
            let grainRect = CGRect(x: gx - r * 0.45, y: gy - r * 0.28, width: r * 0.90, height: r * 0.56)
            ctx.stroke(Path(ellipseIn: grainRect), with: .color(Color(red: 0.32, green: 0.16, blue: 0.04).opacity(0.42)), lineWidth: 1.3)
        }

        // Crisp specular highlight dot + rim flash
        let specR = max(2.2, r * 0.24)
        let specRect = CGRect(x: highlightCenter.x - specR * 0.5, y: highlightCenter.y - specR * 0.5, width: specR, height: specR)
        ctx.fill(Path(ellipseIn: specRect), with: .color(.white.opacity(material == .tungsten ? 0.55 : 0.88)))

        if flash > 0.05 {
            ctx.stroke(spherePath, with: .color(Color(red: 1.0, green: 0.88, blue: 0.40).opacity(flash)), lineWidth: 2.2)
        }
    }

    private func drawWallImpactBar(
        in ctx: inout GraphicsContext,
        x: CGFloat,
        midY: CGFloat,
        height: CGFloat,
        energy: CGFloat,
        color: Color,
        label: String
    ) {
        let clamped = max(0, min(1, energy))
        let bgRect = CGRect(x: x - 3, y: midY - height * 0.5, width: 6, height: height)
        ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: bgRect), with: .color(.white.opacity(0.08)))

        let fillH = height * clamped
        if fillH > 1 {
            let fillRect = CGRect(x: x - 3, y: midY + height * 0.5 - fillH, width: 6, height: fillH)
            ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: fillRect), with: .color(color))
        }

        let txt = Text(label)
            .font(.system(size: 8.5, weight: .bold, design: .monospaced))
            .foregroundColor(clamped > 0.25 ? color : .white.opacity(0.45))
        ctx.draw(ctx.resolve(txt), at: CGPoint(x: x, y: midY + height * 0.5 + 12), anchor: .center)
    }

    private func drawTopHud(
        in ctx: inout GraphicsContext,
        size: CGSize,
        snap: DsMarbleSnapshot,
        material: MarbleMaterial
    ) {
        let rollPct = Int((max(0, min(1, snap.rolling_energy)) * 100).rounded())
        let leftText = Text("\(snap.count) \(material.label.uppercased())  •  TILT CONTROLLER OR CLICK TO SHAKE")
            .font(.system(size: 10.5, weight: .bold, design: .monospaced))
            .foregroundColor(.white.opacity(0.84))
        ctx.draw(ctx.resolve(leftText), at: CGPoint(x: 18, y: 16), anchor: .topLeading)

        let rightText = Text("IMPACTS \(snap.total_collisions)  •  ROLL \(rollPct)%  •  G (\(String(format: "%+.2f, %+.2f", snap.gravity_x, snap.gravity_y)))")
            .font(.system(size: 10.5, weight: .bold, design: .monospaced))
            .foregroundColor(.cyan.opacity(0.92))
        ctx.draw(ctx.resolve(rightText), at: CGPoint(x: size.width - 18, y: 16), anchor: .topTrailing)
    }

    private func materialAccentColor(_ material: MarbleMaterial) -> Color {
        switch material {
        case .steel: return Color(red: 0.55, green: 0.85, blue: 1.0)
        case .glass: return Color(red: 0.20, green: 0.96, blue: 1.0)
        case .tungsten: return Color(red: 0.72, green: 0.76, blue: 0.90)
        case .wood: return Color(red: 0.96, green: 0.66, blue: 0.30)
        }
    }
}
