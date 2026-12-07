import CDualSenseCore
import SwiftUI

/// Playable Touchpad Air Hockey mini-game showcasing 2-finger capacitive touchpad tracking,
/// spatial stereo HD haptic wall/paddle bounces, R2/Click Turbo Smash, RGB goal flashes, and Player LEDs score.
public struct AirHockeyGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var engine = AirHockeyEngine()

    public init() {}

    public var body: some View {
        VStack(spacing: 12) {
            scoreboardHeader

            TimelineView(.animation) { timeline in
                let now = timeline.date.timeIntervalSinceReferenceDate
                let liveTouch = store.visualState.withLock { ($0.input.touch.0, $0.input.touch.1) }

                GeometryReader { geo in
                    ZStack {
                        Canvas { ctx, size in
                            engine.render(in: &ctx, size: size, now: now, f1: liveTouch.0, f2: liveTouch.1)
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .strokeBorder(
                                    LinearGradient(
                                        colors: [Color.cyan.opacity(0.45), Color.white.opacity(0.10), Color.pink.opacity(0.38)],
                                        startPoint: .topLeading,
                                        endPoint: .bottomTrailing
                                    ),
                                    lineWidth: 1.5
                                )
                        )
                        .gesture(
                            DragGesture(minimumDistance: 0)
                                .onChanged { value in
                                    engine.setPointerTarget(location: value.location, in: geo.size)
                                }
                                .onEnded { _ in
                                    engine.clearPointerTarget()
                                }
                        )

                        if let winner = engine.winner {
                            matchOverOverlay(winner: winner)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .shadow(color: .black.opacity(0.5), radius: 18, y: 6)

            controlsFooter
        }
        .padding(16)
        .onAppear {
            store.enterGameAudioMode(useMarbles: false)
            store.setGameTriggers(
                l2: ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF)),
                r2: ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_FEEDBACK), p0: 3, p1: 6)
            )
            store.setGameLightbar(r: 0, g: 175, b: 255)
            store.setGamePlayerLeds(0x00)
            engine.start(store: store)
        }
        .onDisappear {
            engine.stop()
        }
    }

    // MARK: - Top Scoreboard Header

    private var scoreboardHeader: some View {
        HStack(spacing: 14) {
            // Player score pill
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("PLAYER (LEFT)")
                        .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(.cyan.opacity(0.9))
                    HStack(spacing: 4) {
                        ForEach(0..<5, id: \.self) { idx in
                            RoundedRectangle(cornerRadius: 2)
                                .fill(idx < engine.playerScoreUI ? Color.cyan : Color.white.opacity(0.14))
                                .frame(width: 14, height: 5)
                                .shadow(color: idx < engine.playerScoreUI ? .cyan.opacity(0.8) : .clear, radius: 4)
                        }
                    }
                }
                Text("\(engine.playerScoreUI)")
                    .font(.system(size: 26, weight: .black, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(.white)
                    .frame(minWidth: 28)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(Color.cyan.opacity(0.10))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.cyan.opacity(0.30), lineWidth: 1))
            )

            Spacer()

            VStack(spacing: 3) {
                Text("TOUCHPAD AIR HOCKEY • FIRST TO 5")
                    .font(.system(size: 11, weight: .black, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.9))

                HStack(spacing: 8) {
                    statusChip(
                        label: engine.f1ActiveUI ? "F1 TOUCH" : "L-STICK",
                        active: engine.f1ActiveUI,
                        color: .cyan
                    )
                    statusChip(
                        label: "F2 SHIELD",
                        active: engine.f2ActiveUI,
                        color: .pink
                    )
                    statusChip(
                        label: "TURBO SMASH",
                        active: engine.turboUI,
                        color: .yellow
                    )
                }
            }

            Spacer()

            // AI score pill
            HStack(spacing: 10) {
                Text("\(engine.aiScoreUI)")
                    .font(.system(size: 26, weight: .black, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(.white)
                    .frame(minWidth: 28)

                VStack(alignment: .trailing, spacing: 2) {
                    Text("DUALSENSE AI")
                        .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(Color(red: 1.0, green: 0.34, blue: 0.48))
                    HStack(spacing: 4) {
                        ForEach(0..<5, id: \.self) { idx in
                            let filled = (4 - idx) < engine.aiScoreUI
                            RoundedRectangle(cornerRadius: 2)
                                .fill(filled ? Color(red: 1.0, green: 0.30, blue: 0.45) : Color.white.opacity(0.14))
                                .frame(width: 14, height: 5)
                        }
                    }
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(Color(red: 1.0, green: 0.25, blue: 0.40).opacity(0.10))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(Color(red: 1.0, green: 0.28, blue: 0.45).opacity(0.30), lineWidth: 1)
                    )
            )
        }
    }

    private func statusChip(label: String, active: Bool, color: Color) -> some View {
        HStack(spacing: 4) {
            Circle()
                .fill(active ? color : Color.white.opacity(0.22))
                .frame(width: 6, height: 6)
            Text(label)
                .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                .foregroundStyle(active ? color : .white.opacity(0.55))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(
            Capsule()
                .fill(active ? color.opacity(0.16) : Color.white.opacity(0.05))
                .overlay(Capsule().strokeBorder(active ? color.opacity(0.55) : Color.white.opacity(0.08), lineWidth: 0.8))
        )
    }

    // MARK: - Controls Footer & Victory Overlay

    private var controlsFooter: some View {
        HStack(spacing: 14) {
            Label("Finger 1 / L-Stick: Striker", systemImage: "hand.point.up.left.fill")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.white.opacity(0.76))

            Text("•").foregroundStyle(.white.opacity(0.3))

            Label("Finger 2: Mini-Shield", systemImage: "shield.lefthalf.filled")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.pink.opacity(0.9))

            Text("•").foregroundStyle(.white.opacity(0.3))

            Label("Touchpad Click / R2: Turbo Smash", systemImage: "bolt.fill")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.yellow.opacity(0.9))

            Spacer()

            Button {
                engine.restartMatch()
            } label: {
                Label("Restart (✕)", systemImage: "arrow.counterclockwise")
                    .font(.system(size: 11.5, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(.cyan)
            .foregroundStyle(.black)
            .controlSize(.small)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Color.white.opacity(0.045))
                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.white.opacity(0.10), lineWidth: 1))
        )
    }

    private func matchOverOverlay(winner: HockeyWinner) -> some View {
        let playerWon = (winner == .player)
        let accent = playerWon ? Color.cyan : Color(red: 1.0, green: 0.30, blue: 0.45)

        return VStack(spacing: 14) {
            Image(systemName: playerWon ? "trophy.fill" : "cpu.fill")
                .font(.system(size: 38, weight: .bold))
                .foregroundStyle(accent)
                .shadow(color: accent.opacity(0.75), radius: 12)

            Text(playerWon ? "VICTORY — RINK DOMINATED!" : "AI WINS THE MATCH")
                .font(.system(size: 22, weight: .black, design: .rounded))
                .foregroundStyle(.white)

            Text("Final Score: \(engine.playerScoreUI) – \(engine.aiScoreUI)")
                .font(.system(size: 14, weight: .bold, design: .monospaced))
                .foregroundStyle(.white.opacity(0.84))

            Button {
                engine.restartMatch()
            } label: {
                Label("Play Again (Press ✕)", systemImage: "play.fill")
                    .font(.system(size: 13, weight: .bold))
                    .padding(.horizontal, 14)
                    .padding(.vertical, 6)
            }
            .buttonStyle(.borderedProminent)
            .tint(accent)
            .foregroundStyle(.black)
        }
        .padding(.horizontal, 32)
        .padding(.vertical, 26)
        .background(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .fill(.ultraThinMaterial)
                .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(Color.black.opacity(0.55)))
                .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous).strokeBorder(accent.opacity(0.65), lineWidth: 1.5))
        )
        .shadow(color: .black.opacity(0.65), radius: 24)
    }
}

// MARK: - Simulation Engine

private enum HockeyWinner: Equatable {
    case player
    case ai
}

private final class HockeyTimerBox: @unchecked Sendable {
    private let lock = NSLock()
    private var timer: Timer?

    func replace(with newTimer: Timer?) {
        lock.lock()
        let old = timer
        timer = newTimer
        lock.unlock()
        old?.invalidate()
    }

    deinit {
        lock.lock()
        let t = timer
        timer = nil
        lock.unlock()
        t?.invalidate()
    }
}

@MainActor
private final class AirHockeyEngine: ObservableObject {
    @Published var playerScoreUI: Int = 0
    @Published var aiScoreUI: Int = 0
    @Published var winner: HockeyWinner? = nil
    @Published var f1ActiveUI: Bool = false
    @Published var f2ActiveUI: Bool = false
    @Published var turboUI: Bool = false

    private struct SparkParticle {
        var x: Double
        var y: Double
        var vx: Double
        var vy: Double
        var life: Double
        var maxLife: Double
        var r: Double
        var g: Double
        var b: Double
    }

    private struct ShockRing {
        var x: Double
        var y: Double
        var born: TimeInterval
        var maxRadius: Double
        var color: Color
    }

    // Isotropic world coordinate dimensions
    private let worldW: Double = 1.68
    private let worldH: Double = 1.00
    private let goalMinY: Double = 0.32
    private let goalMaxY: Double = 0.68
    private let paddleR: Double = 0.068
    private let shieldR: Double = 0.048
    private let puckR: Double = 0.042

    // Simulation state (mutated only on @MainActor timer, read cleanly by Canvas)
    private var playerPos = CGPoint(x: 0.28, y: 0.50)
    private var playerVel = CGVector.zero
    private var aiPos = CGPoint(x: 1.40, y: 0.50)
    private var aiVel = CGVector.zero

    private var shieldActive = false
    private var shieldPos = CGPoint(x: 0.16, y: 0.50)
    private var shieldVel = CGVector.zero

    private var puckPos = CGPoint(x: 0.84, y: 0.50)
    private var puckVel = CGVector(dx: -0.95, dy: 0.38)
    private var puckTrail: [CGPoint] = []

    private var particles: [SparkParticle] = []
    private var rings: [ShockRing] = []

    private var turboActive = false
    private var turboBurstUntil: TimeInterval = 0
    private var prevTurboInput = false
    private var prevButtons: UInt32 = 0

    private var playerScore = 0
    private var aiScore = 0
    private var matchWinner: HockeyWinner? = nil

    private var goalBannerText: String? = nil
    private var goalBannerColor: Color = .cyan
    private var goalBannerUntil: TimeInterval = 0
    private var faceOffFreezeUntil: TimeInterval = 0
    private var lightbarRestoreAt: TimeInterval = 0
    private var lightbarFlashActive = false

    private var lastTickTime: TimeInterval = 0
    private var lastBounceSfxTime: TimeInterval = 0
    private var pointerTargetWorld: CGPoint? = nil

    private weak var store: ControllerStore?
    private let timerBox = HockeyTimerBox()

    func start(store: ControllerStore) {
        self.store = store
        restartMatch()

        let timer = Timer(timeInterval: 1.0 / 120.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tick()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        timerBox.replace(with: timer)
    }

    func stop() {
        timerBox.replace(with: nil)
        store = nil
    }

    func restartMatch() {
        let now = Date.timeIntervalSinceReferenceDate
        playerScore = 0
        aiScore = 0
        matchWinner = nil
        playerScoreUI = 0
        aiScoreUI = 0
        winner = nil
        goalBannerText = nil
        particles.removeAll(keepingCapacity: true)
        rings.removeAll(keepingCapacity: true)
        playerPos = CGPoint(x: 0.26, y: 0.50)
        playerVel = .zero
        aiPos = CGPoint(x: worldW - 0.26, y: 0.50)
        aiVel = .zero
        servePuck(towardPlayer: true, now: now)
        lastTickTime = now
        store?.setGamePlayerLeds(0x00)
        store?.setGameLightbar(r: 0, g: 175, b: 255)
        lightbarFlashActive = false
    }

    func setPointerTarget(location: CGPoint, in size: CGSize) {
        let layout = computeLayout(size: size)
        guard layout.scale > 1 else { return }
        let wx = Double((location.x - layout.rinkRect.minX) / layout.scale)
        let wy = Double((location.y - layout.rinkRect.minY) / layout.scale)
        pointerTargetWorld = CGPoint(x: wx, y: wy)
    }

    func clearPointerTarget() {
        pointerTargetWorld = nil
    }

    // MARK: - 120 Hz Simulation Tick

    private func tick() {
        guard let store else { return }
        let now = Date.timeIntervalSinceReferenceDate
        let dt = lastTickTime > 0 ? min(1.0 / 30.0, max(1.0 / 240.0, now - lastTickTime)) : (1.0 / 120.0)
        lastTickTime = now

        let input = store.visualState.withLock { $0.input }
        let risingButtons = input.buttons & ~prevButtons
        prevButtons = input.buttons

        // Restore lightbar after temporary goal/smash flashes
        if lightbarFlashActive && now >= lightbarRestoreAt {
            lightbarFlashActive = false
            store.setGameLightbar(r: 0, g: 175, b: 255)
        }

        // Cross (✕) quick rematch when match is over
        if matchWinner != nil {
            if (risingButtons & UInt32(DS_BTN_CROSS)) != 0 {
                restartMatch()
            }
            stepEffects(dt: dt, now: now)
            return
        }

        // 1. Touchpad & Stick Striker Control
        let t0 = input.touch.0
        let t1 = input.touch.1
        let f1Active = t0.active
        let f2Active = t1.active
        if f1Active != f1ActiveUI { f1ActiveUI = f1Active }
        if f2Active != f2ActiveUI { f2ActiveUI = f2Active }

        let prevPlayer = playerPos
        let minPX = paddleR + 0.025
        let maxPX = worldW * 0.5 - paddleR - 0.01
        let minPY = paddleR + 0.02
        let maxPY = worldH - paddleR - 0.02

        if t0.active {
            let nx = Double(t0.x) / 1920.0
            let ny = Double(t0.y) / 1080.0
            let tx = minPX + nx * (maxPX - minPX)
            let ty = minPY + ny * (maxPY - minPY)
            let blend = min(1.0, dt * 42.0)
            playerPos.x += (tx - playerPos.x) * blend
            playerPos.y += (ty - playerPos.y) * blend
        } else if let ptr = pointerTargetWorld {
            let tx = clamp(ptr.x, minPX, maxPX)
            let ty = clamp(ptr.y, minPY, maxPY)
            let blend = min(1.0, dt * 36.0)
            playerPos.x += (tx - playerPos.x) * blend
            playerPos.y += (ty - playerPos.y) * blend
        } else {
            let lx = (Double(input.lx) - 128.0) / 128.0
            let ly = (Double(input.ly) - 128.0) / 128.0
            let mag = hypot(lx, ly)
            if mag > 0.12 {
                let speed = 1.45
                playerPos.x = clamp(playerPos.x + lx * speed * dt, minPX, maxPX)
                playerPos.y = clamp(playerPos.y + ly * speed * dt, minPY, maxPY)
            }
        }
        playerPos.x = clamp(playerPos.x, minPX, maxPX)
        playerPos.y = clamp(playerPos.y, minPY, maxPY)
        playerVel = CGVector(
            dx: clamp((playerPos.x - prevPlayer.x) / dt, -3.2, 3.2),
            dy: clamp((playerPos.y - prevPlayer.y) / dt, -3.2, 3.2)
        )

        // 2. Finger 2 Defensive Mini-Shield
        let prevShield = shieldPos
        if t1.active {
            shieldActive = true
            let sMinX = shieldR + 0.02
            let sMaxX = worldW * 0.5 - shieldR - 0.015
            let sMinY = shieldR + 0.02
            let sMaxY = worldH - shieldR - 0.02
            let nx2 = Double(t1.x) / 1920.0
            let ny2 = Double(t1.y) / 1080.0
            let tx2 = sMinX + nx2 * (sMaxX - sMinX)
            let ty2 = sMinY + ny2 * (sMaxY - sMinY)
            let blend = min(1.0, dt * 42.0)
            shieldPos.x += (tx2 - shieldPos.x) * blend
            shieldPos.y += (ty2 - shieldPos.y) * blend
            shieldVel = CGVector(
                dx: clamp((shieldPos.x - prevShield.x) / dt, -2.6, 2.6),
                dy: clamp((shieldPos.y - prevShield.y) / dt, -2.6, 2.6)
            )
        } else {
            shieldActive = false
            shieldVel = .zero
        }

        // 3. Turbo Smash (Touchpad Click OR R2 Trigger pull)
        let turboPressed = ((input.buttons & UInt32(DS_BTN_TOUCHPAD)) != 0) || (input.r2 > 140)
        if turboPressed && !prevTurboInput {
            turboBurstUntil = now + 0.26
            store.playGameSfx(UInt8(DS_EVT_GEAR_SHIFT), intensity: 0.55, pan: Float(puckPan))
        }
        prevTurboInput = turboPressed
        turboActive = turboPressed || (now < turboBurstUntil)
        if turboActive != turboUI { turboUI = turboActive }

        // 4. Adaptive AI Striker/Goalie
        stepAI(dt: dt)

        // 5. Sub-stepped Puck Physics
        if now >= faceOffFreezeUntil {
            let subSteps = 4
            let subDt = dt / Double(subSteps)
            for _ in 0..<subSteps {
                stepPuckSubstep(dt: subDt, now: now, store: store)
                if matchWinner != nil || now < faceOffFreezeUntil {
                    break
                }
            }
        }

        // Update puck trail
        puckTrail.append(puckPos)
        if puckTrail.count > 20 {
            puckTrail.removeFirst(puckTrail.count - 20)
        }

        stepEffects(dt: dt, now: now)
    }

    private func stepAI(dt: Double) {
        let minAX = worldW * 0.5 + paddleR + 0.02
        let maxAX = worldW - paddleR - 0.03
        let minAY = paddleR + 0.02
        let maxAY = worldH - paddleR - 0.02

        let difficulty = 1.0 + Double(playerScore) * 0.09
        let maxSpeed = 1.18 * difficulty
        let homeX = worldW - 0.19

        var targetX = homeX
        var targetY = worldH * 0.5

        if puckPos.x > worldW * 0.46 {
            if puckPos.x <= aiPos.x + 0.03 {
                // Attack incoming puck toward player's goal
                let aimGoalY = worldH * 0.5 + clamp((puckPos.y - worldH * 0.5) * 0.4, -0.14, 0.14)
                let dirToGoalX = -puckPos.x
                let dirToGoalY = aimGoalY - puckPos.y
                let len = max(0.01, hypot(dirToGoalX, dirToGoalY))
                // Position slightly behind puck relative to target line
                targetX = clamp(puckPos.x - (dirToGoalX / len) * (paddleR * 0.65), minAX, maxAX)
                targetY = clamp(puckPos.y - (dirToGoalY / len) * (paddleR * 0.65), minAY, maxAY)
            } else {
                // Puck is behind AI near corner — swing clear around so we don't own-goal
                targetX = maxAX
                let clearSideY = puckPos.y < worldH * 0.5 ? (puckPos.y + 0.22) : (puckPos.y - 0.22)
                targetY = clamp(clearSideY, minAY, maxAY)
            }
        } else {
            // Patrol goal slot and anticipate incoming trajectory
            targetX = homeX
            if puckVel.dx > 0.05 {
                let timeToReach = clamp((homeX - puckPos.x) / max(0.2, puckVel.dx), 0.0, 0.9)
                var predictedY = puckPos.y + puckVel.dy * timeToReach
                if predictedY < 0 { predictedY = -predictedY }
                if predictedY > worldH { predictedY = 2 * worldH - predictedY }
                targetY = clamp(predictedY, goalMinY - 0.05, goalMaxY + 0.05)
            } else {
                targetY = clamp(worldH * 0.5 + (puckPos.y - worldH * 0.5) * 0.35, goalMinY, goalMaxY)
            }
        }

        let prevAI = aiPos
        let dx = targetX - aiPos.x
        let dy = targetY - aiPos.y
        let dist = hypot(dx, dy)
        if dist > 0.002 {
            let step = min(dist, maxSpeed * dt)
            aiPos.x = clamp(aiPos.x + (dx / dist) * step, minAX, maxAX)
            aiPos.y = clamp(aiPos.y + (dy / dist) * step, minAY, maxAY)
        }
        aiVel = CGVector(
            dx: clamp((aiPos.x - prevAI.x) / dt, -2.4, 2.4),
            dy: clamp((aiPos.y - prevAI.y) / dt, -2.4, 2.4)
        )
    }

    private func stepPuckSubstep(dt: Double, now: TimeInterval, store: ControllerStore) {
        puckPos.x += puckVel.dx * dt
        puckPos.y += puckVel.dy * dt

        // Subtle air-table glide damping
        let damp = pow(0.92, dt)
        puckVel.dx *= damp
        puckVel.dy *= damp

        // Gentle minimum drift if puck stalls in center play
        let curSpeed = hypot(puckVel.dx, puckVel.dy)
        if curSpeed > 2.95 {
            let s = 2.95 / curSpeed
            puckVel.dx *= s
            puckVel.dy *= s
        }

        // Paddle collisions
        resolveCircleBounce(
            otherPos: playerPos,
            otherVel: playerVel,
            otherRadius: paddleR,
            isTurbo: turboActive,
            isShield: false,
            now: now,
            store: store
        )

        if shieldActive {
            resolveCircleBounce(
                otherPos: shieldPos,
                otherVel: shieldVel,
                otherRadius: shieldR,
                isTurbo: false,
                isShield: true,
                now: now,
                store: store
            )
        }

        resolveCircleBounce(
            otherPos: aiPos,
            otherVel: aiVel,
            otherRadius: paddleR,
            isTurbo: false,
            isShield: false,
            now: now,
            store: store
        )

        // Top & Bottom Wall Bounces
        if puckPos.y < puckR {
            puckPos.y = puckR
            if puckVel.dy < 0 {
                puckVel.dy = -puckVel.dy * 0.96
                onWallBounce(at: CGPoint(x: puckPos.x, y: 0.0), speed: abs(puckVel.dy), now: now, store: store)
            }
        } else if puckPos.y > worldH - puckR {
            puckPos.y = worldH - puckR
            if puckVel.dy > 0 {
                puckVel.dy = -puckVel.dy * 0.96
                onWallBounce(at: CGPoint(x: puckPos.x, y: worldH), speed: abs(puckVel.dy), now: now, store: store)
            }
        }

        // Rounded Goal Post Corners (ensure sharp bank shots off posts feel realistic)
        let posts = [
            CGPoint(x: 0.0, y: goalMinY),
            CGPoint(x: 0.0, y: goalMaxY),
            CGPoint(x: worldW, y: goalMinY),
            CGPoint(x: worldW, y: goalMaxY),
        ]
        for post in posts {
            let dx = puckPos.x - post.x
            let dy = puckPos.y - post.y
            let dist = hypot(dx, dy)
            let minDist = puckR + 0.014
            if dist < minDist && dist > 1e-6 {
                let nx = dx / dist
                let ny = dy / dist
                puckPos.x = post.x + nx * minDist
                puckPos.y = post.y + ny * minDist
                let vn = puckVel.dx * nx + puckVel.dy * ny
                if vn < 0 {
                    puckVel.dx -= 1.92 * vn * nx
                    puckVel.dy -= 1.92 * vn * ny
                    onWallBounce(at: post, speed: abs(vn), now: now, store: store)
                }
            }
        }

        // Left / Right Walls vs Goal Slots
        let inGoalSlot = (puckPos.y > goalMinY + puckR * 0.25) && (puckPos.y < goalMaxY - puckR * 0.25)
        if !inGoalSlot {
            if puckPos.x < puckR {
                puckPos.x = puckR
                if puckVel.dx < 0 {
                    puckVel.dx = -puckVel.dx * 0.96
                    onWallBounce(at: CGPoint(x: 0, y: puckPos.y), speed: abs(puckVel.dx), now: now, store: store)
                }
            } else if puckPos.x > worldW - puckR {
                puckPos.x = worldW - puckR
                if puckVel.dx > 0 {
                    puckVel.dx = -puckVel.dx * 0.96
                    onWallBounce(at: CGPoint(x: worldW, y: puckPos.y), speed: abs(puckVel.dx), now: now, store: store)
                }
            }
        } else {
            // Goal scored!
            if puckPos.x < -puckR * 0.55 {
                scoreGoal(playerScored: false, now: now, store: store)
            } else if puckPos.x > worldW + puckR * 0.55 {
                scoreGoal(playerScored: true, now: now, store: store)
            }
        }
    }

    private func resolveCircleBounce(
        otherPos: CGPoint,
        otherVel: CGVector,
        otherRadius: Double,
        isTurbo: Bool,
        isShield: Bool,
        now: TimeInterval,
        store: ControllerStore
    ) {
        let dx = puckPos.x - otherPos.x
        let dy = puckPos.y - otherPos.y
        let minDist = puckR + otherRadius
        let dist = hypot(dx, dy)
        guard dist < minDist else { return }

        let nx = dist > 1e-5 ? dx / dist : 1.0
        let ny = dist > 1e-5 ? dy / dist : 0.0
        puckPos.x = otherPos.x + nx * minDist
        puckPos.y = otherPos.y + ny * minDist

        let relVx = puckVel.dx - otherVel.dx
        let relVy = puckVel.dy - otherVel.dy
        let relVn = relVx * nx + relVy * ny
        guard relVn < 0 else { return }

        let restitution = isTurbo ? 1.18 : (isShield ? 1.08 : 0.96)
        puckVel.dx -= (1.0 + restitution) * relVn * nx
        puckVel.dy -= (1.0 + restitution) * relVn * ny

        // Transfer tangential/forward striker momentum
        puckVel.dx += otherVel.dx * 0.38
        puckVel.dy += otherVel.dy * 0.38

        var speed = hypot(puckVel.dx, puckVel.dy)
        let minKick = isTurbo ? 2.25 : (isShield ? 1.35 : 0.92)
        if isTurbo {
            let boosted = max(minKick, min(2.95, speed * 1.42))
            if speed > 1e-4 {
                puckVel.dx = (puckVel.dx / speed) * boosted
                puckVel.dy = (puckVel.dy / speed) * boosted
            } else {
                puckVel.dx = nx * boosted
                puckVel.dy = ny * boosted
            }
            speed = boosted
        } else if speed < minKick {
            if speed > 1e-4 {
                puckVel.dx = (puckVel.dx / speed) * minKick
                puckVel.dy = (puckVel.dy / speed) * minKick
            } else {
                puckVel.dx = nx * minKick
                puckVel.dy = ny * minKick
            }
            speed = minKick
        }

        let hitPoint = CGPoint(x: otherPos.x + nx * otherRadius, y: otherPos.y + ny * otherRadius)
        let pan = Float(clamp((puckPos.x / worldW) * 2.0 - 1.0, -1.0, 1.0))

        if isTurbo {
            spawnSparks(at: hitPoint, count: 20, rgb: (1.0, 0.85, 0.22), speedScale: 1.55)
            rings.append(ShockRing(x: hitPoint.x, y: hitPoint.y, born: now, maxRadius: 0.26, color: .yellow))
            store.playGameSfx(UInt8(DS_EVT_PISTOL_SHOT), intensity: 1.0, pan: pan)
            store.pulseGameRumble(left: 140, right: 205, durationMs: 68)
            flashLightbar(r: 255, g: 195, b: 25, duration: 0.22, now: now, store: store)
        } else if isShield {
            // Force puck deflection away from player goal
            puckVel.dx = max(abs(puckVel.dx), 1.20)
            spawnSparks(at: hitPoint, count: 14, rgb: (1.0, 0.28, 0.82), speedScale: 1.2)
            rings.append(ShockRing(x: hitPoint.x, y: hitPoint.y, born: now, maxRadius: 0.18, color: .pink))
            triggerBounceSfx(speed: speed, pan: pan, now: now, store: store)
            store.pulseGameRumble(left: 115, right: 55, durationMs: 42)
        } else {
            let isPlayerSide = (otherPos.x < worldW * 0.5)
            spawnSparks(at: hitPoint, count: 10, rgb: isPlayerSide ? (0.2, 0.95, 1.0) : (1.0, 0.35, 0.45), speedScale: 1.0)
            triggerBounceSfx(speed: speed, pan: pan, now: now, store: store)
        }
    }

    private func onWallBounce(at point: CGPoint, speed: Double, now: TimeInterval, store: ControllerStore) {
        let pan = Float(clamp((point.x / worldW) * 2.0 - 1.0, -1.0, 1.0))
        spawnSparks(at: point, count: 7, rgb: (0.45, 0.90, 1.0), speedScale: 0.75)
        triggerBounceSfx(speed: speed, pan: pan, now: now, store: store)
    }

    private func triggerBounceSfx(speed: Double, pan: Float, now: TimeInterval, store: ControllerStore) {
        guard (now - lastBounceSfxTime) >= 0.036 else { return }
        lastBounceSfxTime = now
        let intensity = Float(clamp(speed / 2.2, 0.35, 1.0))
        store.playGameSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: intensity, pan: pan)
    }

    private func scoreGoal(playerScored: Bool, now: TimeInterval, store: ControllerStore) {
        let goalX = playerScored ? worldW : 0.0
        let goalPt = CGPoint(x: goalX, y: clamp(puckPos.y, goalMinY, goalMaxY))

        if playerScored {
            playerScore += 1
            playerScoreUI = playerScore
            let ledMask = UInt8((1 << min(5, max(0, playerScore))) - 1)
            store.setGamePlayerLeds(ledMask)
            store.playGameSfx(UInt8(DS_EVT_SAFE_VAULT_OPEN), intensity: 1.0, pan: 0.0)
            store.pulseGameRumble(left: 170, right: 225, durationMs: 145)
            flashLightbar(r: 0, g: 255, b: 235, duration: 0.70, now: now, store: store)
            spawnSparks(at: goalPt, count: 38, rgb: (0.15, 1.0, 0.95), speedScale: 1.8)
            rings.append(ShockRing(x: goalPt.x, y: goalPt.y, born: now, maxRadius: 0.42, color: .cyan))
            goalBannerText = "PLAYER GOAL!"
            goalBannerColor = .cyan
        } else {
            aiScore += 1
            aiScoreUI = aiScore
            store.playGameSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 1.0, pan: -0.55)
            store.pulseGameRumble(left: 245, right: 170, durationMs: 165)
            flashLightbar(r: 255, g: 28, b: 50, duration: 0.70, now: now, store: store)
            spawnSparks(at: goalPt, count: 36, rgb: (1.0, 0.22, 0.36), speedScale: 1.7)
            rings.append(ShockRing(x: goalPt.x, y: goalPt.y, born: now, maxRadius: 0.42, color: Color(red: 1.0, green: 0.25, blue: 0.40)))
            goalBannerText = "AI GOAL!"
            goalBannerColor = Color(red: 1.0, green: 0.30, blue: 0.45)
        }
        goalBannerUntil = now + 1.05

        if playerScore >= 5 {
            matchWinner = .player
            winner = .player
        } else if aiScore >= 5 {
            matchWinner = .ai
            winner = .ai
        } else {
            servePuck(towardPlayer: !playerScored, now: now)
        }
    }

    private func servePuck(towardPlayer: Bool, now: TimeInterval) {
        puckPos = CGPoint(x: worldW * 0.5, y: worldH * 0.5)
        let angle = Double.random(in: -0.45...0.45)
        let dir = towardPlayer ? -1.0 : 1.0
        let speed = 0.85
        puckVel = CGVector(dx: dir * cos(angle) * speed, dy: sin(angle) * speed)
        puckTrail.removeAll(keepingCapacity: true)
        faceOffFreezeUntil = now + 0.48
    }

    private func flashLightbar(r: UInt8, g: UInt8, b: UInt8, duration: TimeInterval, now: TimeInterval, store: ControllerStore) {
        store.setGameLightbar(r: r, g: g, b: b)
        lightbarFlashActive = true
        lightbarRestoreAt = now + duration
    }

    private func spawnSparks(at point: CGPoint, count: Int, rgb: (Double, Double, Double), speedScale: Double) {
        for _ in 0..<count {
            let a = Double.random(in: 0..<(Double.pi * 2))
            let spd = Double.random(in: 0.35...1.45) * speedScale
            let life = Double.random(in: 0.22...0.52)
            particles.append(
                SparkParticle(
                    x: point.x,
                    y: point.y,
                    vx: cos(a) * spd,
                    vy: sin(a) * spd,
                    life: life,
                    maxLife: life,
                    r: rgb.0,
                    g: rgb.1,
                    b: rgb.2
                )
            )
        }
        if particles.count > 160 {
            particles.removeFirst(particles.count - 160)
        }
    }

    private func stepEffects(dt: Double, now: TimeInterval) {
        for i in particles.indices.reversed() {
            particles[i].x += particles[i].vx * dt
            particles[i].y += particles[i].vy * dt
            particles[i].vx *= pow(0.18, dt)
            particles[i].vy *= pow(0.18, dt)
            particles[i].life -= dt
            if particles[i].life <= 0 {
                particles.remove(at: i)
            }
        }
        rings.removeAll { (now - $0.born) > 0.45 }
    }

    private var puckPan: Double {
        clamp((puckPos.x / worldW) * 2.0 - 1.0, -1.0, 1.0)
    }

    // MARK: - Canvas Rendering

    private struct RinkLayout {
        let rinkRect: CGRect
        let scale: CGFloat
    }

    private func computeLayout(size: CGSize) -> RinkLayout {
        let padX: CGFloat = 30
        let padY: CGFloat = 22
        let wUnits = CGFloat(worldW)
        let hUnits = CGFloat(worldH)
        let scale = max(20, min((size.width - padX * 2) / wUnits, (size.height - padY * 2) / hUnits))
        let w = wUnits * scale
        let h = hUnits * scale
        let rect = CGRect(x: (size.width - w) * 0.5, y: (size.height - h) * 0.5, width: w, height: h)
        return RinkLayout(rinkRect: rect, scale: scale)
    }

    func render(in ctx: inout GraphicsContext, size: CGSize, now: TimeInterval, f1: DsTouchPoint, f2: DsTouchPoint) {
        // Dark arena backdrop
        ctx.fill(
            Path(CGRect(origin: .zero, size: size)),
            with: .radialGradient(
                Gradient(colors: [
                    Color(red: 0.045, green: 0.068, blue: 0.125),
                    Color(red: 0.018, green: 0.022, blue: 0.045),
                ]),
                center: CGPoint(x: size.width * 0.5, y: size.height * 0.5),
                startRadius: 20,
                endRadius: max(size.width, size.height) * 0.72
            )
        )

        let layout = computeLayout(size: size)
        let rink = layout.rinkRect
        let s = layout.scale
        let cornerR = 0.08 * s
        let rinkPath = RoundedRectangle(cornerRadius: cornerR, style: .continuous).path(in: rink)

        // Ice floor fill + air perforation dot grid + rink lines
        ctx.drawLayer { table in
            table.clip(to: rinkPath)

            table.fill(
                rinkPath,
                with: .linearGradient(
                    Gradient(colors: [
                        Color(red: 0.032, green: 0.052, blue: 0.095),
                        Color(red: 0.020, green: 0.032, blue: 0.068),
                        Color(red: 0.042, green: 0.035, blue: 0.085),
                    ]),
                    startPoint: CGPoint(x: rink.minX, y: rink.midY),
                    endPoint: CGPoint(x: rink.maxX, y: rink.midY)
                )
            )

            // Air table micro-vent dots
            let cols = 24
            let rows = 14
            for c in 1..<cols {
                for r in 1..<rows {
                    let vx = rink.minX + rink.width * CGFloat(c) / CGFloat(cols)
                    let vy = rink.minY + rink.height * CGFloat(r) / CGFloat(rows)
                    table.fill(Path(ellipseIn: CGRect(x: vx - 0.8, y: vy - 0.8, width: 1.6, height: 1.6)), with: .color(.white.opacity(0.06)))
                }
            }

            // Center line & center face-off circle
            var midLine = Path()
            midLine.move(to: CGPoint(x: rink.midX, y: rink.minY))
            midLine.addLine(to: CGPoint(x: rink.midX, y: rink.maxY))
            table.stroke(midLine, with: .color(.white.opacity(0.18)), style: StrokeStyle(lineWidth: 2.0, dash: [8, 8]))

            let centerR = 0.19 * s
            table.stroke(
                Path(ellipseIn: CGRect(x: rink.midX - centerR, y: rink.midY - centerR, width: centerR * 2, height: centerR * 2)),
                with: .color(Color.cyan.opacity(0.24)),
                lineWidth: 2.0
            )

            // Goal creases
            let creaseR = CGFloat(goalMaxY - goalMinY) * 0.52 * s
            table.stroke(
                Path(ellipseIn: CGRect(x: rink.minX - creaseR, y: rink.midY - creaseR, width: creaseR * 2, height: creaseR * 2)),
                with: .color(Color.cyan.opacity(0.35)),
                lineWidth: 2.0
            )
            table.stroke(
                Path(ellipseIn: CGRect(x: rink.maxX - creaseR, y: rink.midY - creaseR, width: creaseR * 2, height: creaseR * 2)),
                with: .color(Color(red: 1.0, green: 0.28, blue: 0.45).opacity(0.35)),
                lineWidth: 2.0
            )

            // Shockwave rings
            for ring in rings {
                let age = max(0.0, now - ring.born)
                let t = min(1.0, age / 0.45)
                let rc = CGPoint(x: rink.minX + CGFloat(ring.x) * s, y: rink.minY + CGFloat(ring.y) * s)
                let rr = CGFloat(ring.maxRadius * t) * s
                table.stroke(
                    Path(ellipseIn: CGRect(x: rc.x - rr, y: rc.y - rr, width: rr * 2, height: rr * 2)),
                    with: .color(ring.color.opacity((1.0 - t) * 0.85)),
                    lineWidth: max(1.0, 3.2 * CGFloat(1.0 - t))
                )
            }

            // Puck trail
            if puckTrail.count >= 2 {
                for k in 1..<puckTrail.count {
                    let frac = Double(k) / Double(puckTrail.count)
                    let p0 = CGPoint(x: rink.minX + puckTrail[k - 1].x * s, y: rink.minY + puckTrail[k - 1].y * s)
                    let p1 = CGPoint(x: rink.minX + puckTrail[k].x * s, y: rink.minY + puckTrail[k].y * s)
                    var seg = Path()
                    seg.move(to: p0)
                    seg.addLine(to: p1)
                    let trailCol = turboActive ? Color.yellow : Color(red: 0.25, green: 0.92, blue: 1.0)
                    table.stroke(
                        seg,
                        with: .color(trailCol.opacity(0.40 * frac * frac)),
                        style: StrokeStyle(lineWidth: max(2.0, CGFloat(puckR) * s * 1.45 * CGFloat(frac)), lineCap: .round)
                    )
                }
            }

            // Sparks
            for p in particles {
                let alpha = max(0.0, min(1.0, p.life / p.maxLife))
                let pt = CGPoint(x: rink.minX + CGFloat(p.x) * s, y: rink.minY + CGFloat(p.y) * s)
                let pr = max(1.5, 3.6 * CGFloat(alpha))
                table.fill(
                    Path(ellipseIn: CGRect(x: pt.x - pr, y: pt.y - pr, width: pr * 2, height: pr * 2)),
                    with: .color(Color(red: p.r, green: p.g, blue: p.b).opacity(alpha))
                )
            }

            // Finger 2 Mini-Shield + subtle energy tether to Striker
            if shieldActive {
                let sc = CGPoint(x: rink.minX + shieldPos.x * s, y: rink.minY + shieldPos.y * s)
                let pc = CGPoint(x: rink.minX + playerPos.x * s, y: rink.minY + playerPos.y * s)
                var tether = Path()
                tether.move(to: pc)
                tether.addLine(to: sc)
                table.stroke(tether, with: .color(Color.pink.opacity(0.28)), style: StrokeStyle(lineWidth: 1.4, dash: [4, 4]))

                let sr = CGFloat(shieldR) * s
                let pulse = CGFloat(1.0 + 0.12 * sin(now * 12.0))
                let outerSR = sr * pulse
                table.fill(
                    Path(ellipseIn: CGRect(x: sc.x - outerSR, y: sc.y - outerSR, width: outerSR * 2, height: outerSR * 2)),
                    with: .radialGradient(
                        Gradient(colors: [Color.pink.opacity(0.55), Color.purple.opacity(0.25), .clear]),
                        center: sc,
                        startRadius: sr * 0.2,
                        endRadius: outerSR * 1.25
                    )
                )
                table.stroke(
                    Path(ellipseIn: CGRect(x: sc.x - sr, y: sc.y - sr, width: sr * 2, height: sr * 2)),
                    with: .color(Color.pink),
                    lineWidth: 2.6
                )
                let lbl = Text("F2 SHIELD")
                    .font(.system(size: 8.5, weight: .bold, design: .monospaced))
                    .foregroundColor(.pink)
                table.draw(table.resolve(lbl), at: CGPoint(x: sc.x, y: sc.y - sr - 9), anchor: .center)
            }

            // Player Striker (with Golden Turbo Smash aura when active!)
            drawStriker(
                in: &table,
                center: CGPoint(x: rink.minX + playerPos.x * s, y: rink.minY + playerPos.y * s),
                radius: CGFloat(paddleR) * s,
                baseColor: turboActive ? Color(red: 1.0, green: 0.82, blue: 0.16) : Color.cyan,
                isTurbo: turboActive,
                now: now
            )

            // AI Striker
            drawStriker(
                in: &table,
                center: CGPoint(x: rink.minX + aiPos.x * s, y: rink.minY + aiPos.y * s),
                radius: CGFloat(paddleR) * s,
                baseColor: Color(red: 1.0, green: 0.28, blue: 0.45),
                isTurbo: false,
                now: now
            )

            // Puck
            let pkC = CGPoint(x: rink.minX + puckPos.x * s, y: rink.minY + puckPos.y * s)
            let pkR = CGFloat(puckR) * s
            table.fill(
                Path(ellipseIn: CGRect(x: pkC.x - pkR * 1.5, y: pkC.y - pkR * 1.5, width: pkR * 3, height: pkR * 3)),
                with: .radialGradient(
                    Gradient(colors: [Color.white.opacity(0.35), Color.cyan.opacity(0.18), .clear]),
                    center: pkC,
                    startRadius: pkR * 0.3,
                    endRadius: pkR * 1.5
                )
            )
            table.fill(
                Path(ellipseIn: CGRect(x: pkC.x - pkR, y: pkC.y - pkR, width: pkR * 2, height: pkR * 2)),
                with: .radialGradient(
                    Gradient(colors: [.white, Color(red: 0.65, green: 0.94, blue: 1.0), Color(red: 0.15, green: 0.55, blue: 0.88)]),
                    center: CGPoint(x: pkC.x - pkR * 0.25, y: pkC.y - pkR * 0.25),
                    startRadius: 0,
                    endRadius: pkR * 1.2
                )
            )
            table.stroke(
                Path(ellipseIn: CGRect(x: pkC.x - pkR, y: pkC.y - pkR, width: pkR * 2, height: pkR * 2)),
                with: .color(.white.opacity(0.9)),
                lineWidth: 1.6
            )
        }

        // Neon outer rails + glowing Goal Slots
        ctx.stroke(rinkPath, with: .color(Color.white.opacity(0.24)), lineWidth: 2.4)
        drawGoalGate(in: &ctx, x: rink.minX, yMin: rink.minY + CGFloat(goalMinY) * s, yMax: rink.minY + CGFloat(goalMaxY) * s, color: .cyan)
        drawGoalGate(in: &ctx, x: rink.maxX, yMin: rink.minY + CGFloat(goalMinY) * s, yMax: rink.minY + CGFloat(goalMaxY) * s, color: Color(red: 1.0, green: 0.28, blue: 0.45))

        // Goal scored banner
        if let banner = goalBannerText, now < goalBannerUntil {
            let alpha = min(1.0, (goalBannerUntil - now) * 2.2)
            let txt = Text(banner)
                .font(.system(size: 32, weight: .black, design: .rounded))
                .foregroundColor(goalBannerColor.opacity(alpha))
            ctx.draw(ctx.resolve(txt), at: CGPoint(x: rink.midX, y: rink.midY - 12), anchor: .center)
        }

        // Subtle live Touchpad mini-indicator in bottom-left corner of Canvas
        if f1.active || f2.active {
            let tag = Text("TOUCHPAD \(f1.active ? "F1(\(f1.x),\(f1.y))" : "") \(f2.active ? "F2(\(f2.x),\(f2.y))" : "")")
                .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                .foregroundColor(.cyan.opacity(0.75))
            ctx.draw(ctx.resolve(tag), at: CGPoint(x: rink.minX + 12, y: rink.maxY - 10), anchor: .bottomLeading)
        }
    }

    private func drawStriker(
        in ctx: inout GraphicsContext,
        center: CGPoint,
        radius: CGFloat,
        baseColor: Color,
        isTurbo: Bool,
        now: TimeInterval
    ) {
        if isTurbo {
            let pulseR = radius * CGFloat(1.55 + 0.18 * sin(now * 24.0))
            ctx.fill(
                Path(ellipseIn: CGRect(x: center.x - pulseR, y: center.y - pulseR, width: pulseR * 2, height: pulseR * 2)),
                with: .radialGradient(
                    Gradient(colors: [Color.yellow.opacity(0.55), Color.orange.opacity(0.25), .clear]),
                    center: center,
                    startRadius: radius * 0.4,
                    endRadius: pulseR
                )
            )
            // Rotating golden turbo aura segments
            let spin = now * 6.5
            for i in 0..<4 {
                let a0 = spin + Double(i) * (Double.pi * 0.5)
                var arc = Path()
                arc.addArc(center: center, radius: radius * 1.24, startAngle: .radians(a0), endAngle: .radians(a0 + 0.65), clockwise: false)
                ctx.stroke(arc, with: .color(.yellow), style: StrokeStyle(lineWidth: 2.8, lineCap: .round))
            }
        }

        let rect = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
        ctx.fill(
            Path(ellipseIn: rect),
            with: .radialGradient(
                Gradient(colors: [
                    Color(red: 0.14, green: 0.18, blue: 0.26),
                    Color(red: 0.06, green: 0.08, blue: 0.14),
                ]),
                center: center,
                startRadius: 2,
                endRadius: radius
            )
        )
        ctx.stroke(Path(ellipseIn: rect), with: .color(baseColor), lineWidth: isTurbo ? 3.5 : 2.6)

        let innerR = radius * 0.44
        let innerRect = CGRect(x: center.x - innerR, y: center.y - innerR, width: innerR * 2, height: innerR * 2)
        ctx.fill(Path(ellipseIn: innerRect), with: .color(baseColor.opacity(0.9)))
        ctx.stroke(Path(ellipseIn: innerRect), with: .color(.white.opacity(0.85)), lineWidth: 1.2)
    }

    private func drawGoalGate(in ctx: inout GraphicsContext, x: CGFloat, yMin: CGFloat, yMax: CGFloat, color: Color) {
        var gate = Path()
        gate.move(to: CGPoint(x: x, y: yMin))
        gate.addLine(to: CGPoint(x: x, y: yMax))
        ctx.stroke(gate, with: .color(color.opacity(0.95)), style: StrokeStyle(lineWidth: 6.0, lineCap: .round))
        ctx.stroke(gate, with: .color(.white.opacity(0.85)), style: StrokeStyle(lineWidth: 2.0, lineCap: .round))

        for py in [yMin, yMax] {
            ctx.fill(Path(ellipseIn: CGRect(x: x - 4.5, y: py - 4.5, width: 9, height: 9)), with: .color(.white))
        }
    }

    private func clamp(_ v: Double, _ lo: Double, _ hi: Double) -> Double {
        max(lo, min(hi, v))
    }
}
