import CDualSenseCore
import SwiftUI

/// Playable 6-DOF Gyro Starfighter mini-game featuring calibrated IMU aiming + cockpit roll banking,
/// R2 Weapon rapid-fire dual plasma cannons, L2 Bow piercing Railgun charge & shockwave blast,
/// escalating asteroid/drone waves, directional L/R shield hit haptics, and dynamic RGB Shield Lightbar.
public struct StarfighterGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var engine = StarfighterEngine()

    public init() {}

    public var body: some View {
        VStack(spacing: 12) {
            hudHeader

            TimelineView(.animation) { timeline in
                let now = timeline.date.timeIntervalSinceReferenceDate
                let liveVisual = store.visualState.withLock { ($0.input, $0.imu) }

                GeometryReader { geo in
                    ZStack {
                        Canvas { ctx, size in
                            engine.render(in: &ctx, size: size, now: now, input: liveVisual.0, imu: liveVisual.1)
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .strokeBorder(
                                    LinearGradient(
                                        colors: [shieldAccentColor.opacity(0.55), Color.purple.opacity(0.32), Color.cyan.opacity(0.35)],
                                        startPoint: .topLeading,
                                        endPoint: .bottomTrailing
                                    ),
                                    lineWidth: 1.5
                                )
                        )
                        .gesture(
                            DragGesture(minimumDistance: 0)
                                .onChanged { value in
                                    engine.setPointerAim(location: value.location, in: geo.size, firing: true)
                                }
                                .onEnded { _ in
                                    engine.setPointerAim(location: nil, in: geo.size, firing: false)
                                }
                        )

                        if let banner = engine.waveBanner {
                            Text(banner)
                                .font(.system(size: 16, weight: .black, design: .monospaced))
                                .foregroundStyle(.cyan)
                                .padding(.horizontal, 18)
                                .padding(.vertical, 8)
                                .background(
                                    Capsule()
                                        .fill(Color.black.opacity(0.65))
                                        .overlay(Capsule().strokeBorder(Color.cyan.opacity(0.6), lineWidth: 1))
                                )
                                .allowsHitTesting(false)
                                .offset(y: -geo.size.height * 0.30)
                        }

                        if engine.gameOver {
                            gameOverOverlay
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .shadow(color: .black.opacity(0.55), radius: 20, y: 6)

            controlsFooter
        }
        .padding(16)
        .onAppear {
            store.enterGameAudioMode(useMarbles: false)
            store.setGameTriggers(
                l2: ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_BOW), p0: 1, p1: 8, p2: 7, p3: 6),
                r2: ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_WEAPON), p0: 2, p1: 5, p2: 6)
            )
            store.setGameLightbar(r: 0, g: 215, b: 255)
            store.setGamePlayerLeds(0x01)
            engine.start(store: store)
        }
        .onDisappear {
            engine.stop()
        }
    }

    private var shieldAccentColor: Color {
        if engine.shieldHPUI > 60 { return .cyan }
        if engine.shieldHPUI > 30 { return .orange }
        return Color(red: 1.0, green: 0.24, blue: 0.34)
    }

    // MARK: - Top HUD Header

    private var hudHeader: some View {
        HStack(spacing: 14) {
            // Wave & 5 Player LEDs indicator
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text("WAVE \(engine.waveUI)")
                        .font(.system(size: 14, weight: .black, design: .monospaced))
                        .foregroundStyle(.white)
                    Text("(\(engine.killsInWaveUI)/\(engine.waveTargetUI))")
                        .font(.system(size: 11, weight: .bold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(.cyan.opacity(0.85))
                }
                HStack(spacing: 4) {
                    ForEach(0..<5, id: \.self) { idx in
                        let lit = idx < min(5, engine.waveUI)
                        RoundedRectangle(cornerRadius: 2)
                            .fill(lit ? Color.white : Color.white.opacity(0.14))
                            .frame(width: 16, height: 5)
                            .shadow(color: lit ? .white.opacity(0.75) : .clear, radius: 4)
                    }
                    Text("LEDs")
                        .font(.system(size: 8.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.45))
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(Color.white.opacity(0.055))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.white.opacity(0.10), lineWidth: 1))
            )

            // Shield HP meter (tracks Lightbar Cyan -> Amber -> Red)
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Label("SHIELDS", systemImage: "shield.fill")
                        .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(shieldAccentColor)
                    Spacer()
                    Text("\(engine.shieldHPUI)%")
                        .font(.system(size: 11.5, weight: .black, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(shieldAccentColor)
                }

                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.white.opacity(0.10))
                        Capsule()
                            .fill(shieldAccentColor)
                            .frame(width: max(0, geo.size.width * CGFloat(engine.shieldHPUI) / 100.0))
                            .shadow(color: shieldAccentColor.opacity(0.7), radius: 5)
                    }
                }
                .frame(height: 8)
            }
            .frame(minWidth: 180, maxWidth: 240)
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(shieldAccentColor.opacity(0.09))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(shieldAccentColor.opacity(0.35), lineWidth: 1))
            )

            Spacer()

            // Score & Combo
            HStack(spacing: 14) {
                if engine.comboUI > 1 {
                    Text("\(engine.comboUI)x COMBO")
                        .font(.system(size: 11, weight: .black, design: .monospaced))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Capsule().fill(Color.purple.opacity(0.28)))
                        .overlay(Capsule().strokeBorder(Color.purple.opacity(0.7), lineWidth: 1))
                        .foregroundStyle(Color(red: 0.88, green: 0.68, blue: 1.0))
                }

                VStack(alignment: .trailing, spacing: 1) {
                    Text("SCORE")
                        .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.55))
                    Text("\(engine.scoreUI)")
                        .font(.system(size: 22, weight: .black, design: .rounded))
                        .monospacedDigit()
                        .foregroundStyle(.white)
                }
            }

            Button {
                store.recenterIMU()
                engine.recenterGyro()
            } label: {
                Label("Recenter Gyro", systemImage: "gyroscope")
                    .font(.system(size: 11.5, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .tint(.cyan)
            .controlSize(.small)
        }
    }

    // MARK: - Controls Footer & Game Over

    private var controlsFooter: some View {
        HStack(spacing: 14) {
            Label("6-DOF Gyro / L-Stick: Aim", systemImage: "scope")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.cyan.opacity(0.9))

            Text("•").foregroundStyle(.white.opacity(0.3))

            Label("R2 (0x25 Weapon): Dual Plasma", systemImage: "bolt.horizontal.fill")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.white.opacity(0.8))

            Text("•").foregroundStyle(.white.opacity(0.3))

            Label("L2 (0x22 Bow): Charge & Blast Railgun", systemImage: "sparkles")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(Color(red: 0.82, green: 0.56, blue: 1.0))

            Spacer()

            Button {
                engine.restartGame()
            } label: {
                Label("Restart (✕)", systemImage: "arrow.counterclockwise")
                    .font(.system(size: 11.5, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(.purple)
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

    private var gameOverOverlay: some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.shield.fill")
                .font(.system(size: 40, weight: .bold))
                .foregroundStyle(Color(red: 1.0, green: 0.30, blue: 0.42))
                .shadow(color: .red.opacity(0.75), radius: 12)

            Text("SHIELDS DEPLETED")
                .font(.system(size: 24, weight: .black, design: .rounded))
                .foregroundStyle(.white)

            Text("Wave \(engine.waveUI) Reached  •  Final Score \(engine.scoreUI)")
                .font(.system(size: 14, weight: .bold, design: .monospaced))
                .foregroundStyle(.white.opacity(0.85))

            Button {
                engine.restartGame()
            } label: {
                Label("Launch Again (Press ✕)", systemImage: "play.fill")
                    .font(.system(size: 13, weight: .bold))
                    .padding(.horizontal, 16)
                    .padding(.vertical, 6)
            }
            .buttonStyle(.borderedProminent)
            .tint(.cyan)
            .foregroundStyle(.black)
        }
        .padding(.horizontal, 32)
        .padding(.vertical, 26)
        .background(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .fill(.ultraThinMaterial)
                .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(Color.black.opacity(0.60)))
                .overlay(
                    RoundedRectangle(cornerRadius: 20, style: .continuous)
                        .strokeBorder(Color(red: 1.0, green: 0.30, blue: 0.42).opacity(0.7), lineWidth: 1.5)
                )
        )
        .shadow(color: .black.opacity(0.68), radius: 26)
    }
}

// MARK: - Starfighter Simulation Engine

private final class StarfighterTimerBox: @unchecked Sendable {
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
private final class StarfighterEngine: ObservableObject {
    @Published var scoreUI: Int = 0
    @Published var waveUI: Int = 1
    @Published var shieldHPUI: Int = 100
    @Published var killsInWaveUI: Int = 0
    @Published var waveTargetUI: Int = 10
    @Published var gameOver: Bool = false
    @Published var waveBanner: String? = "WAVE 1 — ENGAGE"
    @Published var comboUI: Int = 1

    private enum EnemyKind {
        case asteroid
        case scout
    }

    private struct Star {
        var x: Double // -1..1
        var y: Double // -1..1
        var z: Double // 0.05..1.0
        var brightness: Double
    }

    private struct Enemy {
        var id: Int
        var kind: EnemyKind
        var x: Double // 0..1 normalized screen center
        var y: Double // 0..1
        var z: Double // 1.0 far -> 0.06 impact
        var vx: Double
        var vy: Double
        var vz: Double
        var baseRadius: Double
        var rotAngle: Double
        var rotSpeed: Double
        var hp: Int
        var maxHp: Int
        var hitFlash: Double
        var phase: Double
        var sides: Int
    }

    private struct PlasmaBolt {
        var startX: Double
        var startY: Double
        var targetX: Double
        var targetY: Double
        var born: TimeInterval
        var duration: TimeInterval
    }

    private struct RailBeam {
        var targetX: Double
        var targetY: Double
        var born: TimeInterval
        var power: Double
    }

    private struct Shockwave {
        var x: Double
        var y: Double
        var born: TimeInterval
        var color: Color
        var maxRadiusScale: Double
    }

    private struct SpaceParticle {
        var x: Double
        var y: Double
        var vx: Double
        var vy: Double
        var life: Double
        var maxLife: Double
        var r: Double
        var g: Double
        var b: Double
        var size: Double
    }

    // Simulation state
    private var stars: [Star] = []
    private var enemies: [Enemy] = []
    private var bolts: [PlasmaBolt] = []
    private var railBeams: [RailBeam] = []
    private var shockwaves: [Shockwave] = []
    private var particles: [SpaceParticle] = []

    private var reticleX: Double = 0.5
    private var reticleY: Double = 0.5
    private var stickOffsetX: Double = 0.0
    private var stickOffsetY: Double = 0.0
    private var yawAnchor: Double? = nil
    private var pitchAnchor: Double? = nil
    private var bankDeg: Double = 0.0

    private var pointerAimNorm: CGPoint? = nil
    private var pointerFiring: Bool = false

    private var railCharge: Double = 0.0
    private var railArmed: Bool = false
    private var railNeedsReset: Bool = false
    private var lastBowCreakTime: TimeInterval = 0
    private var lastPlasmaShotTime: TimeInterval = 0
    private var muzzleFlashL: Double = 0.0
    private var muzzleFlashR: Double = 0.0
    private var alternateWing: Bool = false

    private var shieldHitFlashL: Double = 0.0
    private var shieldHitFlashR: Double = 0.0
    private var screenShake: Double = 0.0

    private var score: Int = 0
    private var wave: Int = 1
    private var killsInWave: Int = 0
    private var waveTarget: Int = 10
    private var shieldHP: Int = 100
    private var combo: Int = 1
    private var comboExpiresAt: TimeInterval = 0
    private var isGameOver: Bool = false

    private var nextEnemyId: Int = 1
    private var nextSpawnAt: TimeInterval = 0
    private var waveBannerExpiresAt: TimeInterval = 0
    private var prevButtons: UInt32 = 0
    private var prevR2: UInt8 = 0
    private var lastTickTime: TimeInterval = 0

    // Lightbar state management
    private var lightbarFlashRGB: (UInt8, UInt8, UInt8)? = nil
    private var lightbarFlashUntil: TimeInterval = 0
    private var lastLightbarSentAt: TimeInterval = 0
    private var lastLightbarSentRGB: (UInt8, UInt8, UInt8) = (0, 215, 255)

    private weak var store: ControllerStore?
    private let timerBox = StarfighterTimerBox()

    func start(store: ControllerStore) {
        self.store = store
        initStarfield()
        restartGame()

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

    func recenterGyro() {
        if let imu = store?.visualState.withLock({ $0.imu }) {
            yawAnchor = Double(imu.yaw_deg)
            pitchAnchor = Double(imu.pitch_deg)
        } else {
            yawAnchor = nil
            pitchAnchor = nil
        }
        stickOffsetX = 0
        stickOffsetY = 0
    }

    func restartGame() {
        let now = Date.timeIntervalSinceReferenceDate
        enemies.removeAll(keepingCapacity: true)
        bolts.removeAll(keepingCapacity: true)
        railBeams.removeAll(keepingCapacity: true)
        shockwaves.removeAll(keepingCapacity: true)
        particles.removeAll(keepingCapacity: true)

        score = 0
        wave = 1
        killsInWave = 0
        waveTarget = 10
        shieldHP = 100
        combo = 1
        isGameOver = false
        railCharge = 0
        railArmed = false
        railNeedsReset = false
        muzzleFlashL = 0
        muzzleFlashR = 0
        shieldHitFlashL = 0
        shieldHitFlashR = 0
        screenShake = 0
        nextSpawnAt = now + 0.35
        waveBanner = "WAVE 1 — ENGAGE"
        waveBannerExpiresAt = now + 2.0

        scoreUI = 0
        waveUI = 1
        killsInWaveUI = 0
        waveTargetUI = 10
        shieldHPUI = 100
        comboUI = 1
        gameOver = false

        recenterGyro()
        lastTickTime = now
        lightbarFlashRGB = nil
        store?.setGamePlayerLeds(0x01)
        sendShieldLightbar(now: now, force: true)
    }

    func setPointerAim(location: CGPoint?, in size: CGSize, firing: Bool) {
        if let loc = location, size.width > 1, size.height > 1 {
            pointerAimNorm = CGPoint(
                x: clamp(Double(loc.x / size.width), 0.05, 0.95),
                y: clamp(Double(loc.y / size.height), 0.06, 0.94)
            )
            pointerFiring = firing
        } else {
            pointerAimNorm = nil
            pointerFiring = false
        }
    }

    private func initStarfield() {
        stars = (0..<130).map { _ in
            Star(
                x: Double.random(in: -1.0...1.0),
                y: Double.random(in: -1.0...1.0),
                z: Double.random(in: 0.08...1.0),
                brightness: Double.random(in: 0.35...1.0)
            )
        }
    }

    // MARK: - 120 Hz Simulation Tick

    private func tick() {
        guard let store else { return }
        let now = Date.timeIntervalSinceReferenceDate
        let dt = lastTickTime > 0 ? min(1.0 / 30.0, max(1.0 / 240.0, now - lastTickTime)) : (1.0 / 120.0)
        lastTickTime = now

        let (input, imu) = store.visualState.withLock { ($0.input, $0.imu) }
        let risingButtons = input.buttons & ~prevButtons
        prevButtons = input.buttons

        // Step starfield parallax continuously
        let starSpeed = isGameOver ? 0.14 : (0.42 + Double(wave) * 0.06)
        for i in stars.indices {
            stars[i].z -= starSpeed * dt
            if stars[i].z <= 0.05 {
                stars[i].x = Double.random(in: -1.0...1.0)
                stars[i].y = Double.random(in: -1.0...1.0)
                stars[i].z = 1.0
                stars[i].brightness = Double.random(in: 0.35...1.0)
            }
        }

        // Decay screen & banner effects
        muzzleFlashL = max(0, muzzleFlashL - dt * 11.0)
        muzzleFlashR = max(0, muzzleFlashR - dt * 11.0)
        shieldHitFlashL = max(0, shieldHitFlashL - dt * 3.2)
        shieldHitFlashR = max(0, shieldHitFlashR - dt * 3.2)
        screenShake = max(0, screenShake - dt * 2.8)
        if waveBanner != nil && now >= waveBannerExpiresAt {
            waveBanner = nil
        }
        if combo > 1 && now >= comboExpiresAt {
            combo = 1
            comboUI = 1
        }

        if isGameOver {
            if (risingButtons & UInt32(DS_BTN_CROSS)) != 0 {
                restartGame()
            }
            stepEffects(dt: dt, now: now)
            updateLightbar(now: now)
            return
        }

        // Recenter on Options or Triangle shortcut
        if (risingButtons & (UInt32(DS_BTN_OPTIONS) | UInt32(DS_BTN_TRIANGLE))) != 0 {
            store.recenterIMU()
            recenterGyro()
        }

        // 1. 6-DOF Gyro Aiming + Left Stick fine aim + Cockpit Roll Banking
        if yawAnchor == nil {
            yawAnchor = Double(imu.yaw_deg)
            pitchAnchor = Double(imu.pitch_deg)
        }
        let anchorY = yawAnchor ?? 0.0
        let anchorP = pitchAnchor ?? 0.0
        let yawDelta = wrapAngleDeg(Double(imu.yaw_deg) - anchorY)
        let pitchDelta = wrapAngleDeg(Double(imu.pitch_deg) - anchorP)

        let lx = (Double(input.lx) - 128.0) / 128.0
        let ly = (Double(input.ly) - 128.0) / 128.0
        if hypot(lx, ly) > 0.12 {
            stickOffsetX = clamp(stickOffsetX + lx * 0.85 * dt, -0.45, 0.45)
            stickOffsetY = clamp(stickOffsetY + ly * 0.85 * dt, -0.44, 0.44)
        }

        if let ptr = pointerAimNorm {
            reticleX = Double(ptr.x)
            reticleY = Double(ptr.y)
        } else {
            let targetRX = clamp(0.5 - yawDelta / 32.0 + stickOffsetX, 0.05, 0.95)
            let targetRY = clamp(0.5 - pitchDelta / 22.0 + stickOffsetY, 0.06, 0.94)
            let aimBlend = min(1.0, dt * 28.0)
            reticleX += (targetRX - reticleX) * aimBlend
            reticleY += (targetRY - reticleY) * aimBlend
        }

        let targetBank = clamp(Double(imu.roll_deg) * 0.65 + lx * 14.0, -34.0, 34.0)
        bankDeg += (targetBank - bankDeg) * min(1.0, dt * 16.0)

        let aimPan = Float(clamp(reticleX * 2.0 - 1.0, -1.0, 1.0))

        // 2. R2 Weapon: Rapid-Fire Dual Plasma Cannons
        let r2TriggerActive = (input.r2 >= 155) || pointerFiring
        let r2Rising = (input.r2 >= 155 && prevR2 < 155)
        prevR2 = input.r2
        if r2TriggerActive && (r2Rising || (now - lastPlasmaShotTime) >= 0.112) {
            lastPlasmaShotTime = now
            firePlasmaCannons(now: now, pan: aimPan, store: store)
        }

        // 3. L2 Bow: Hold to Charge Piercing Railgun -> Release/Break for Shockwave Blast
        if input.l2 < 50 {
            railNeedsReset = false
        }
        if !railNeedsReset && input.l2 > 65 {
            railArmed = true
            railCharge = min(1.0, railCharge + dt * 1.32)
            if railCharge < 0.98 && (now - lastBowCreakTime) >= 0.16 {
                lastBowCreakTime = now
                store.playGameSfx(UInt8(DS_EVT_BOW_CREAK), intensity: Float(0.35 + 0.35 * railCharge), pan: -0.35)
            }
        }
        let railShouldFire = railArmed && (
            (input.l2 < 55 && railCharge >= 0.28) ||
            (input.l2_force_status == 2 && railCharge >= 0.96)
        )
        if railShouldFire {
            let power = railCharge
            railArmed = false
            railCharge = 0.0
            if input.l2 >= 55 {
                railNeedsReset = true
            }
            fireRailgunBlast(power: power, now: now, pan: aimPan, store: store)
        } else if railArmed && input.l2 < 55 {
            railArmed = false
            railCharge = 0.0
        }

        // 4. Spawn & Advance Enemies
        let maxActive = 4 + min(10, wave * 2)
        if enemies.count < maxActive && now >= nextSpawnAt {
            spawnEnemy(now: now)
            let interval = max(0.32, 1.05 - Double(wave) * 0.11)
            nextSpawnAt = now + Double.random(in: interval * 0.7...interval * 1.25)
        }

        stepEnemies(dt: dt, now: now, store: store)
        stepEffects(dt: dt, now: now)
        updateLightbar(now: now)
    }

    // MARK: - Weapons

    private func firePlasmaCannons(now: TimeInterval, pan: Float, store: ControllerStore) {
        alternateWing.toggle()
        let wingOriginX = alternateWing ? 0.22 : 0.78
        if alternateWing {
            muzzleFlashL = 1.0
        } else {
            muzzleFlashR = 1.0
        }

        bolts.append(
            PlasmaBolt(
                startX: wingOriginX,
                startY: 0.95,
                targetX: reticleX,
                targetY: reticleY,
                born: now,
                duration: 0.10
            )
        )
        // Also fire companion twin tracer slightly staggered for true dual-cannon feel
        let otherX = alternateWing ? 0.78 : 0.22
        bolts.append(
            PlasmaBolt(
                startX: otherX,
                startY: 0.95,
                targetX: reticleX + Double.random(in: -0.012...0.012),
                targetY: reticleY + Double.random(in: -0.012...0.012),
                born: now,
                duration: 0.11
            )
        )

        store.playGameSfx(UInt8(DS_EVT_PISTOL_SHOT), intensity: 0.72, pan: pan)
        store.pulseGameRumble(left: 48, right: 78, durationMs: 32)
        setFlashLightbar(r: 80, g: 245, b: 255, duration: 0.06, now: now)

        // Check closest target under reticle cone
        var hitIndex: Int? = nil
        var bestZ = Double.infinity
        for i in enemies.indices {
            let e = enemies[i]
            let hitR = (e.baseRadius / max(0.16, e.z)) + 0.042
            let d = hypot(e.x - reticleX, e.y - reticleY)
            if d <= hitR && e.z < bestZ {
                bestZ = e.z
                hitIndex = i
            }
        }

        if let idx = hitIndex {
            damageEnemy(at: idx, damage: 1, now: now, railKill: false, store: store)
        }
    }

    private func fireRailgunBlast(power: Double, now: TimeInterval, pan: Float, store: ControllerStore) {
        muzzleFlashL = 1.0
        muzzleFlashR = 1.0
        screenShake = 0.65 * power
        railBeams.append(RailBeam(targetX: reticleX, targetY: reticleY, born: now, power: power))
        shockwaves.append(Shockwave(x: reticleX, y: reticleY, born: now, color: Color(red: 0.78, green: 0.35, blue: 1.0), maxRadiusScale: 0.95 * (0.65 + 0.45 * power)))

        store.playGameSfx(UInt8(DS_EVT_SHOTGUN_BLAST), intensity: Float(0.78 + 0.22 * power), pan: pan)
        store.pulseGameRumble(left: 220, right: 248, durationMs: 135)
        setFlashLightbar(r: 215, g: 45, b: 255, duration: 0.24, now: now)

        let beamRadius = 0.14 * (0.65 + 0.55 * power)
        for i in enemies.indices.reversed() {
            let e = enemies[i]
            let dist = hypot(e.x - reticleX, e.y - reticleY)
            let effR = (e.baseRadius / max(0.16, e.z)) + beamRadius
            if dist <= effR {
                damageEnemy(at: i, damage: 4, now: now, railKill: true, store: store)
            } else if power >= 0.72 {
                // Screen-wide shockwave pushback + chip damage
                enemies[i].z = min(0.95, enemies[i].z + 0.18 * power)
                enemies[i].hitFlash = 0.8
                if power >= 0.90 {
                    damageEnemy(at: i, damage: 1, now: now, railKill: true, store: store)
                }
            }
        }
    }

    // MARK: - Enemies & Waves

    private func spawnEnemy(now: TimeInterval) {
        let isScout = Double.random(in: 0...1) < min(0.60, 0.24 + Double(wave) * 0.08)
        let x = Double.random(in: 0.16...0.84)
        let y = Double.random(in: 0.16...0.78)
        let hp = isScout ? (wave >= 4 ? 2 : 1) : (1 + min(2, wave / 2))
        let vz = isScout ? (0.19 + Double(wave) * 0.025) : (0.14 + Double(wave) * 0.020)

        let enemy = Enemy(
            id: nextEnemyId,
            kind: isScout ? .scout : .asteroid,
            x: x,
            y: y,
            z: 1.0,
            vx: Double.random(in: -0.08...0.08),
            vy: Double.random(in: -0.05...0.05),
            vz: vz,
            baseRadius: isScout ? 0.024 : Double.random(in: 0.026...0.036),
            rotAngle: Double.random(in: 0...(Double.pi * 2)),
            rotSpeed: Double.random(in: -2.8...2.8),
            hp: hp,
            maxHp: hp,
            hitFlash: 0,
            phase: Double.random(in: 0...(Double.pi * 2)),
            sides: Int.random(in: 6...8)
        )
        nextEnemyId += 1
        enemies.append(enemy)
    }

    private func stepEnemies(dt: Double, now: TimeInterval, store: ControllerStore) {
        for i in enemies.indices.reversed() {
            enemies[i].z -= enemies[i].vz * dt
            enemies[i].rotAngle += enemies[i].rotSpeed * dt
            enemies[i].hitFlash = max(0, enemies[i].hitFlash - dt * 6.5)

            if enemies[i].kind == .scout {
                enemies[i].phase += dt * 3.8
                enemies[i].x = clamp(enemies[i].x + cos(enemies[i].phase) * 0.24 * dt, 0.08, 0.92)
                enemies[i].y = clamp(enemies[i].y + sin(enemies[i].phase * 0.7) * 0.12 * dt, 0.10, 0.84)
            } else {
                enemies[i].x = clamp(enemies[i].x + enemies[i].vx * dt, 0.08, 0.92)
                enemies[i].y = clamp(enemies[i].y + enemies[i].vy * dt, 0.10, 0.84)
            }

            if enemies[i].z <= 0.075 {
                let impactX = enemies[i].x
                let dmg = enemies[i].kind == .scout ? 20 : 15
                enemies.remove(at: i)
                onShieldImpact(impactX: impactX, damage: dmg, now: now, store: store)
                if isGameOver { break }
            }
        }
    }

    private func damageEnemy(at idx: Int, damage: Int, now: TimeInterval, railKill: Bool, store: ControllerStore) {
        guard idx < enemies.count else { return }
        enemies[idx].hp -= damage
        enemies[idx].hitFlash = 1.0

        let ex = enemies[idx].x
        let ey = enemies[idx].y
        if enemies[idx].hp <= 0 {
            let kind = enemies[idx].kind
            enemies.remove(at: idx)

            combo = min(8, combo + 1)
            comboExpiresAt = now + 2.6
            comboUI = combo

            let basePts = (kind == .scout ? 150 : 100) + (railKill ? 50 : 0)
            score += basePts * combo
            scoreUI = score

            killsInWave += 1
            killsInWaveUI = killsInWave

            let burstColor: (Double, Double, Double) = kind == .scout
                ? (1.0, 0.30, 0.65)
                : (0.25, 0.92, 1.0)
            spawnExplosion(at: CGPoint(x: ex, y: ey), count: railKill ? 26 : 18, rgb: burstColor)
            shockwaves.append(
                Shockwave(
                    x: ex,
                    y: ey,
                    born: now,
                    color: kind == .scout ? .pink : .cyan,
                    maxRadiusScale: 0.14
                )
            )

            if killsInWave >= waveTarget {
                advanceWave(now: now, store: store)
            }
        } else {
            spawnExplosion(at: CGPoint(x: ex, y: ey), count: 7, rgb: (1.0, 0.78, 0.25))
        }
    }

    private func advanceWave(now: TimeInterval, store: ControllerStore) {
        wave += 1
        killsInWave = 0
        waveTarget = 8 + wave * 3
        shieldHP = min(100, shieldHP + 20)

        waveUI = wave
        killsInWaveUI = 0
        waveTargetUI = waveTarget
        shieldHPUI = shieldHP
        waveBanner = "WAVE \(wave) — SHIELDS +20%"
        waveBannerExpiresAt = now + 2.2

        let ledMask = UInt8((1 << min(5, max(1, wave))) - 1)
        store.setGamePlayerLeds(ledMask)
        store.playGameSfx(UInt8(DS_EVT_SAFE_VAULT_OPEN), intensity: 0.9, pan: 0.0)
        setFlashLightbar(r: 60, g: 255, b: 190, duration: 0.45, now: now)
    }

    private func onShieldImpact(impactX: Double, damage: Int, now: TimeInterval, store: ControllerStore) {
        shieldHP = max(0, shieldHP - damage)
        shieldHPUI = shieldHP
        combo = 1
        comboUI = 1
        screenShake = 0.85

        let pan = Float(clamp((impactX - 0.5) * 2.0, -1.0, 1.0))
        if pan <= 0.15 { shieldHitFlashL = 1.0 }
        if pan >= -0.15 { shieldHitFlashR = 1.0 }

        store.playGameSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 0.95, pan: pan)
        let leftRumble = UInt8(pan < 0.2 ? 235 : 110)
        let rightRumble = UInt8(pan > -0.2 ? 235 : 110)
        store.pulseGameRumble(left: leftRumble, right: rightRumble, durationMs: 120)
        setFlashLightbar(r: 255, g: 28, b: 42, duration: 0.30, now: now)

        if shieldHP <= 0 {
            isGameOver = true
            gameOver = true
            waveBanner = nil
        }
    }

    // MARK: - Dynamic Lightbar (Cyan -> Amber -> Pulsing Red)

    private func setFlashLightbar(r: UInt8, g: UInt8, b: UInt8, duration: TimeInterval, now: TimeInterval) {
        lightbarFlashRGB = (r, g, b)
        lightbarFlashUntil = now + duration
        store?.setGameLightbar(r: r, g: g, b: b)
        lastLightbarSentRGB = (r, g, b)
        lastLightbarSentAt = now
    }

    private func updateLightbar(now: TimeInterval) {
        if let flash = lightbarFlashRGB {
            if now < lightbarFlashUntil {
                return
            }
            lightbarFlashRGB = nil
            sendShieldLightbar(now: now, force: true)
            _ = flash
            return
        }
        sendShieldLightbar(now: now, force: false)
    }

    private func sendShieldLightbar(now: TimeInterval, force: Bool) {
        let desired: (UInt8, UInt8, UInt8)
        if shieldHP == 0 {
            desired = (120, 10, 20)
        } else if shieldHP > 60 {
            desired = (0, 215, 255)
        } else if shieldHP > 30 {
            desired = (255, 175, 12)
        } else {
            // Critical shield pulsing red
            let pulse = 0.5 + 0.5 * sin(now * 16.0)
            desired = (
                UInt8(100 + Int(155.0 * pulse)),
                UInt8(8 + Int(22.0 * pulse)),
                UInt8(14 + Int(24.0 * pulse))
            )
        }

        let changed = desired.0 != lastLightbarSentRGB.0 || desired.1 != lastLightbarSentRGB.1 || desired.2 != lastLightbarSentRGB.2
        if force || (changed && (now - lastLightbarSentAt) >= (1.0 / 24.0)) {
            lastLightbarSentAt = now
            lastLightbarSentRGB = desired
            store?.setGameLightbar(r: desired.0, g: desired.1, b: desired.2)
        }
    }

    // MARK: - Effects & Particles

    private func spawnExplosion(at pt: CGPoint, count: Int, rgb: (Double, Double, Double)) {
        for _ in 0..<count {
            let a = Double.random(in: 0..<(Double.pi * 2))
            let spd = Double.random(in: 0.08...0.52)
            let life = Double.random(in: 0.25...0.65)
            particles.append(
                SpaceParticle(
                    x: Double(pt.x),
                    y: Double(pt.y),
                    vx: cos(a) * spd,
                    vy: sin(a) * spd,
                    life: life,
                    maxLife: life,
                    r: rgb.0,
                    g: rgb.1,
                    b: rgb.2,
                    size: Double.random(in: 2.0...5.0)
                )
            )
        }
        if particles.count > 220 {
            particles.removeFirst(particles.count - 220)
        }
    }

    private func stepEffects(dt: Double, now: TimeInterval) {
        for i in particles.indices.reversed() {
            particles[i].x += particles[i].vx * dt
            particles[i].y += particles[i].vy * dt
            particles[i].life -= dt
            if particles[i].life <= 0 {
                particles.remove(at: i)
            }
        }
        bolts.removeAll { (now - $0.born) > $0.duration }
        railBeams.removeAll { (now - $0.born) > 0.36 }
        shockwaves.removeAll { (now - $0.born) > 0.48 }
    }

    // MARK: - Canvas Rendering

    func render(in ctx: inout GraphicsContext, size: CGSize, now: TimeInterval, input: DsInputState, imu: DsImuOutput) {
        let shakeOffsetX = CGFloat(sin(now * 68.0) * screenShake * 7.0)
        let shakeOffsetY = CGFloat(cos(now * 57.0) * screenShake * 5.0)

        ctx.drawLayer { scene in
            scene.translateBy(x: shakeOffsetX, y: shakeOffsetY)

            // Deep cosmic gradient background
            scene.fill(
                Path(CGRect(origin: .zero, size: size)),
                with: .radialGradient(
                    Gradient(colors: [
                        Color(red: 0.045, green: 0.055, blue: 0.135),
                        Color(red: 0.014, green: 0.018, blue: 0.045),
                    ]),
                    center: CGPoint(x: size.width * 0.5, y: size.height * 0.48),
                    startRadius: 20,
                    endRadius: max(size.width, size.height) * 0.78
                )
            )

            // Parallax banked starfield
            let rollRad = bankDeg * .pi / 180.0
            let cosR = cos(rollRad)
            let sinR = sin(rollRad)
            let aimShiftX = (reticleX - 0.5) * 0.22
            let aimShiftY = (reticleY - 0.5) * 0.22

            for star in stars {
                let px = (star.x - aimShiftX) / max(0.08, star.z)
                let py = (star.y - aimShiftY) / max(0.08, star.z)
                let rx = px * cosR - py * sinR
                let ry = px * sinR + py * cosR
                let sx = size.width * CGFloat(0.5 + rx * 0.42)
                let sy = size.height * CGFloat(0.5 + ry * 0.42)
                guard sx >= -10, sx <= size.width + 10, sy >= -10, sy <= size.height + 10 else { continue }

                let radius = CGFloat(max(0.8, (1.0 - star.z) * 2.4))
                let alpha = star.brightness * (1.0 - star.z * 0.65)
                scene.fill(
                    Path(ellipseIn: CGRect(x: sx - radius, y: sy - radius, width: radius * 2, height: radius * 2)),
                    with: .color(Color.white.opacity(alpha))
                )
            }

            // Cockpit horizon banking attitude lines
            drawCockpitHorizon(in: &scene, size: size, rollRad: rollRad, pitchShift: CGFloat(reticleY - 0.5) * 45)

            // Enemies sorted far -> near
            let sortedEnemies = enemies.sorted { $0.z > $1.z }
            for enemy in sortedEnemies {
                drawEnemy(in: &scene, size: size, enemy: enemy)
            }

            // Shockwaves
            for sw in shockwaves {
                let age = max(0.0, now - sw.born)
                let t = min(1.0, age / 0.48)
                let cx = size.width * CGFloat(sw.x)
                let cy = size.height * CGFloat(sw.y)
                let rr = max(size.width, size.height) * CGFloat(sw.maxRadiusScale * t)
                scene.stroke(
                    Path(ellipseIn: CGRect(x: cx - rr, y: cy - rr, width: rr * 2, height: rr * 2)),
                    with: .color(sw.color.opacity((1.0 - t) * 0.85)),
                    lineWidth: max(1.2, 4.5 * CGFloat(1.0 - t))
                )
            }

            // Piercing Railgun beams
            for beam in railBeams {
                let age = max(0.0, now - beam.born)
                let alpha = max(0.0, 1.0 - age / 0.36)
                let tx = size.width * CGFloat(beam.targetX)
                let ty = size.height * CGFloat(beam.targetY)
                for originX in [size.width * 0.24, size.width * 0.76] {
                    var p = Path()
                    p.move(to: CGPoint(x: originX, y: size.height))
                    p.addLine(to: CGPoint(x: tx, y: ty))
                    scene.stroke(p, with: .color(Color(red: 0.78, green: 0.28, blue: 1.0).opacity(alpha * 0.42)), style: StrokeStyle(lineWidth: CGFloat(22.0 * beam.power * alpha), lineCap: .round))
                    scene.stroke(p, with: .color(Color.white.opacity(alpha * 0.95)), style: StrokeStyle(lineWidth: CGFloat(5.0 * alpha), lineCap: .round))
                }
            }

            // Dual Plasma bolts
            for bolt in bolts {
                let t = min(1.0, max(0.0, (now - bolt.born) / bolt.duration))
                let headX = size.width * CGFloat(bolt.startX + (bolt.targetX - bolt.startX) * t)
                let headY = size.height * CGFloat(bolt.startY + (bolt.targetY - bolt.startY) * t)
                let tailT = max(0.0, t - 0.28)
                let tailX = size.width * CGFloat(bolt.startX + (bolt.targetX - bolt.startX) * tailT)
                let tailY = size.height * CGFloat(bolt.startY + (bolt.targetY - bolt.startY) * tailT)

                var p = Path()
                p.move(to: CGPoint(x: tailX, y: tailY))
                p.addLine(to: CGPoint(x: headX, y: headY))
                scene.stroke(p, with: .color(Color.cyan.opacity(0.65)), style: StrokeStyle(lineWidth: 6.0, lineCap: .round))
                scene.stroke(p, with: .color(.white), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
            }

            // Explosion sparks
            for p in particles {
                let alpha = max(0.0, min(1.0, p.life / p.maxLife))
                let px = size.width * CGFloat(p.x)
                let py = size.height * CGFloat(p.y)
                let r = CGFloat(p.size * alpha)
                scene.fill(
                    Path(ellipseIn: CGRect(x: px - r, y: py - r, width: r * 2, height: r * 2)),
                    with: .color(Color(red: p.r, green: p.g, blue: p.b).opacity(alpha))
                )
            }

            // Glowing HUD Targeting Reticle + L2 Railgun Charge Ring
            drawReticle(in: &scene, size: size, now: now, l2Value: Double(input.l2) / 255.0)

            // Wing Cannons & Muzzle Flashes at bottom cockpit frame
            drawCockpitFrame(in: &scene, size: size, rollRad: rollRad)
        }

        // Directional Left / Right Shield Impact Vignette Flashes
        if shieldHitFlashL > 0.01 {
            ctx.fill(
                Path(CGRect(x: 0, y: 0, width: size.width * 0.42, height: size.height)),
                with: .linearGradient(
                    Gradient(colors: [Color.red.opacity(0.45 * shieldHitFlashL), .clear]),
                    startPoint: CGPoint(x: 0, y: size.height * 0.5),
                    endPoint: CGPoint(x: size.width * 0.42, y: size.height * 0.5)
                )
            )
        }
        if shieldHitFlashR > 0.01 {
            ctx.fill(
                Path(CGRect(x: size.width * 0.58, y: 0, width: size.width * 0.42, height: size.height)),
                with: .linearGradient(
                    Gradient(colors: [.clear, Color.red.opacity(0.45 * shieldHitFlashR)]),
                    startPoint: CGPoint(x: size.width * 0.58, y: size.height * 0.5),
                    endPoint: CGPoint(x: size.width, y: size.height * 0.5)
                )
            )
        }

        // Live 6-DOF Gyro attitude badge in top-left of Canvas
        let imuBadge = Text(String(format: "GYRO YAW %+.0f°  PITCH %+.0f°  BANK %+.0f°", imu.yaw_deg, imu.pitch_deg, imu.roll_deg))
            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
            .foregroundColor(.cyan.opacity(0.75))
        ctx.draw(ctx.resolve(imuBadge), at: CGPoint(x: 16, y: 14), anchor: .topLeading)
    }

    private func drawCockpitHorizon(in ctx: inout GraphicsContext, size: CGSize, rollRad: Double, pitchShift: CGFloat) {
        let cx = size.width * 0.5
        let cy = size.height * 0.5 + pitchShift
        let span = min(size.width, size.height) * 0.24
        let dx = CGFloat(cos(rollRad)) * span
        let dy = CGFloat(sin(rollRad)) * span

        var horizon = Path()
        horizon.move(to: CGPoint(x: cx - dx, y: cy - dy))
        horizon.addLine(to: CGPoint(x: cx - dx * 0.35, y: cy - dy * 0.35))
        horizon.move(to: CGPoint(x: cx + dx * 0.35, y: cy + dy * 0.35))
        horizon.addLine(to: CGPoint(x: cx + dx, y: cy + dy))
        ctx.stroke(horizon, with: .color(Color.cyan.opacity(0.22)), style: StrokeStyle(lineWidth: 1.3, dash: [6, 5]))
    }

    private func drawEnemy(in ctx: inout GraphicsContext, size: CGSize, enemy: Enemy) {
        let cx = size.width * CGFloat(enemy.x)
        let cy = size.height * CGFloat(enemy.y)
        let persp = 1.0 / max(0.16, enemy.z)
        let r = min(size.width, size.height) * CGFloat(enemy.baseRadius * persp)
        let danger = max(0.0, min(1.0, (0.35 - enemy.z) / 0.27))

        if enemy.kind == .asteroid {
            var poly = Path()
            for k in 0..<enemy.sides {
                let angle = enemy.rotAngle + Double(k) * (Double.pi * 2 / Double(enemy.sides))
                let jag = (k % 2 == 0) ? 1.0 : 0.72
                let vx = cx + CGFloat(cos(angle) * jag) * r
                let vy = cy + CGFloat(sin(angle) * jag) * r
                if k == 0 {
                    poly.move(to: CGPoint(x: vx, y: vy))
                } else {
                    poly.addLine(to: CGPoint(x: vx, y: vy))
                }
            }
            poly.closeSubpath()

            let fillCol = enemy.hitFlash > 0.1
                ? Color.white.opacity(0.65)
                : Color(red: 0.14 + 0.45 * danger, green: 0.32 * (1 - danger), blue: 0.48).opacity(0.42)
            let strokeCol = enemy.hitFlash > 0.1
                ? Color.white
                : (danger > 0.35 ? Color.orange : Color.cyan)

            ctx.fill(poly, with: .color(fillCol))
            ctx.stroke(poly, with: .color(strokeCol), lineWidth: max(1.6, r * 0.08))
        } else {
            // Neon darting scout drone diamond
            let w = r * 1.15
            let h = r * 0.85
            let cosA = CGFloat(cos(enemy.rotAngle * 0.25))
            let sinA = CGFloat(sin(enemy.rotAngle * 0.25))
            let pts = [
                CGPoint(x: 0, y: -h),
                CGPoint(x: w, y: 0),
                CGPoint(x: 0, y: h * 0.55),
                CGPoint(x: -w, y: 0),
            ].map { pt in
                CGPoint(x: cx + pt.x * cosA - pt.y * sinA, y: cy + pt.x * sinA + pt.y * cosA)
            }

            var ship = Path()
            ship.move(to: pts[0])
            for pt in pts.dropFirst() { ship.addLine(to: pt) }
            ship.closeSubpath()

            let droneColor = enemy.hitFlash > 0.1 ? Color.white : Color(red: 1.0, green: 0.24, blue: 0.56)
            ctx.fill(ship, with: .color(droneColor.opacity(0.32)))
            ctx.stroke(ship, with: .color(droneColor), lineWidth: 2.2)

            // Glowing drone core
            let coreR = max(2.5, r * 0.24)
            ctx.fill(
                Path(ellipseIn: CGRect(x: cx - coreR, y: cy - coreR, width: coreR * 2, height: coreR * 2)),
                with: .color(danger > 0.3 ? .yellow : .pink)
            )
        }

        // Proximity warning ring when close to shields
        if danger > 0.1 {
            let warnR = r * 1.35
            ctx.stroke(
                Path(ellipseIn: CGRect(x: cx - warnR, y: cy - warnR, width: warnR * 2, height: warnR * 2)),
                with: .color(Color.red.opacity(0.55 * danger)),
                style: StrokeStyle(lineWidth: 1.5, dash: [4, 4])
            )
        }
    }

    private func drawReticle(in ctx: inout GraphicsContext, size: CGSize, now: TimeInterval, l2Value: Double) {
        let rx = size.width * CGFloat(reticleX)
        let ry = size.height * CGFloat(reticleY)
        let r: CGFloat = 24
        let activeCharge = max(railCharge, l2Value > 0.25 ? l2Value * 0.3 : 0.0)

        // L2 Railgun charging ring
        if activeCharge > 0.02 {
            let chargeR: CGFloat = 34
            var arc = Path()
            arc.addArc(
                center: CGPoint(x: rx, y: ry),
                radius: chargeR,
                startAngle: .degrees(-90),
                endAngle: .degrees(-90 + 360 * activeCharge),
                clockwise: false
            )
            let chargeCol = railCharge >= 0.92 ? Color(red: 0.90, green: 0.42, blue: 1.0) : Color.purple
            ctx.stroke(arc, with: .color(chargeCol), style: StrokeStyle(lineWidth: 3.4, lineCap: .round))
        }

        // Outer aiming ring + rotated wing brackets
        ctx.stroke(
            Path(ellipseIn: CGRect(x: rx - r, y: ry - r, width: r * 2, height: r * 2)),
            with: .color(Color.cyan.opacity(0.85)),
            lineWidth: 1.8
        )

        var ticks = Path()
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            ticks.move(to: CGPoint(x: rx + CGFloat(dx) * (r - 6), y: ry + CGFloat(dy) * (r - 6)))
            ticks.addLine(to: CGPoint(x: rx + CGFloat(dx) * (r + 8), y: ry + CGFloat(dy) * (r + 8)))
        }
        ctx.stroke(ticks, with: .color(.cyan), lineWidth: 1.8)

        let dotR: CGFloat = 3.2 + CGFloat(sin(now * 10.0) * 0.4)
        ctx.fill(Path(ellipseIn: CGRect(x: rx - dotR, y: ry - dotR, width: dotR * 2, height: dotR * 2)), with: .color(.white))
    }

    private func drawCockpitFrame(in ctx: inout GraphicsContext, size: CGSize, rollRad: Double) {
        let bankLift = CGFloat(sin(rollRad) * 16.0)
        let lx = size.width * 0.24
        let rx = size.width * 0.76
        let ly = size.height - 14 - bankLift
        let ry = size.height - 14 + bankLift

        for (x, y, flash) in [(lx, ly, muzzleFlashL), (rx, ry, muzzleFlashR)] {
            var barrel = Path()
            barrel.move(to: CGPoint(x: x - 10, y: size.height))
            barrel.addLine(to: CGPoint(x: x - 4, y: y - 14))
            barrel.addLine(to: CGPoint(x: x + 4, y: y - 14))
            barrel.addLine(to: CGPoint(x: x + 10, y: size.height))
            barrel.closeSubpath()
            ctx.fill(barrel, with: .color(Color(red: 0.16, green: 0.24, blue: 0.36)))
            ctx.stroke(barrel, with: .color(Color.cyan.opacity(0.65)), lineWidth: 1.4)

            if flash > 0.02 {
                let fr = CGFloat(28.0 * flash)
                let tip = CGPoint(x: x, y: y - 16)
                ctx.fill(
                    Path(ellipseIn: CGRect(x: tip.x - fr, y: tip.y - fr, width: fr * 2, height: fr * 2)),
                    with: .radialGradient(
                        Gradient(colors: [.white, Color.cyan.opacity(0.75 * flash), .clear]),
                        center: tip,
                        startRadius: 1,
                        endRadius: fr
                    )
                )
            }
        }
    }

    private func wrapAngleDeg(_ deg: Double) -> Double {
        var d = deg.truncatingRemainder(dividingBy: 360.0)
        if d > 180.0 { d -= 360.0 }
        if d < -180.0 { d += 360.0 }
        return d
    }

    private func clamp(_ v: Double, _ lo: Double, _ hi: Double) -> Double {
        max(lo, min(hi, v))
    }
}
