import SwiftUI
import CDualSenseCore

/// Deep Sea Sonar & Fishing Reel: IMU Cast, Spatial Nibbles, Dynamic R2 Fight & Touchpad/Stick Reeling.
public struct FishingReelGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var engine = FishingReelEngine()

    public init() {}

    public var body: some View {
        VStack(spacing: 0) {
            arcadeHeaderBar
            Divider().background(Color.white.opacity(0.08))

            TimelineView(.animation) { timeline in
                let now = timeline.date.timeIntervalSinceReferenceDate
                let (input, imu) = store.visualState.withLock { ($0.input, $0.imu) }
                let _ = engine.tick(now: now, input: input, imu: imu, store: store)

                Canvas { ctx, size in
                    engine.render(in: &ctx, size: size, input: input, imu: imu)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(
                    LinearGradient(
                        colors: [
                            Color(red: 0.015, green: 0.04, blue: 0.085),
                            Color(red: 0.02, green: 0.075, blue: 0.13)
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
            }
        }
        .onAppear {
            store.enterGameAudioMode(useMarbles: false)
            engine.activate(store: store)
        }
        .onDisappear {
            engine.deactivate()
            store.resetGameHardware()
        }
    }

    private var arcadeHeaderBar: some View {
        HStack(spacing: 14) {
            HStack(spacing: 8) {
                Image(systemName: "fish.fill")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundColor(.cyan)
                VStack(alignment: .leading, spacing: 1) {
                    Text("DEEP SEA SONAR & FISHING REEL")
                        .font(.system(size: 13, weight: .black, design: .rounded))
                    Text("Flick Forward / ✕ to Cast  •  Jerk Up / R2 on BITE  •  Swipe Down Touchpad / Spin R-Stick to Reel")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundColor(.secondary)
                }
            }

            Spacer()

            HStack(spacing: 12) {
                statPill(label: "CATCHES", value: "\(engine.hudCatchCount)", color: .mint)
                statPill(label: "TOTAL HAUL", value: "\(engine.hudTotalScore)", color: .yellow)
            }

            Button {
                engine.castOrResetAction(store: store)
            } label: {
                Label("Cast / Recast", systemImage: "scope")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Button {
                engine.resetExpedition(store: store)
            } label: {
                Label("Reset Haul", systemImage: "arrow.counterclockwise")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(.cyan)
            .controlSize(.small)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color(red: 0.03, green: 0.055, blue: 0.095))
    }

    private func statPill(label: String, value: String, color: Color) -> some View {
        VStack(alignment: .trailing, spacing: 1) {
            Text(label)
                .font(.system(size: 8, weight: .bold, design: .monospaced))
                .foregroundColor(.secondary)
            Text(value)
                .font(.system(size: 12, weight: .black, design: .monospaced))
                .foregroundColor(color)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .background(Color.white.opacity(0.06))
        .cornerRadius(7)
    }
}

// MARK: - Fishing Reel Engine (@MainActor, 60-120 FPS)

@MainActor
private final class FishingReelEngine: ObservableObject {

    enum FishSpecies: String, CaseIterable {
        case neonTrout = "Neon Trout"
        case cyberMarlin = "Cyber Marlin"
        case goldenKoi = "Golden Koi"
        case abyssalKraken = "Abyssal Kraken"

        var accent: Color {
            switch self {
            case .neonTrout: return .cyan
            case .cyberMarlin: return Color(red: 0.25, green: 0.65, blue: 1.0)
            case .goldenKoi: return Color(red: 1.0, green: 0.80, blue: 0.18)
            case .abyssalKraken: return Color(red: 0.78, green: 0.32, blue: 1.0)
            }
        }

        var weightRangeKg: ClosedRange<Double> {
            switch self {
            case .neonTrout: return 1.8...4.6
            case .cyberMarlin: return 18.0...44.0
            case .goldenKoi: return 4.2...9.8
            case .abyssalKraken: return 65.0...145.0
            }
        }

        var baseScore: Int {
            switch self {
            case .neonTrout: return 300
            case .cyberMarlin: return 850
            case .goldenKoi: return 680
            case .abyssalKraken: return 1800
            }
        }

        var startDistanceM: ClosedRange<Double> {
            switch self {
            case .neonTrout: return 24...32
            case .cyberMarlin: return 36...48
            case .goldenKoi: return 28...38
            case .abyssalKraken: return 44...58
            }
        }

        var aggression: Double {
            switch self {
            case .neonTrout: return 0.75
            case .cyberMarlin: return 1.15
            case .goldenKoi: return 1.00
            case .abyssalKraken: return 1.38
            }
        }
    }

    enum GamePhase {
        case readyToCast
        case casting
        case waitingForBite
        case biting
        case fighting
        case caughtBanner
        case snappedBanner
    }

    enum FightState: String {
        case calm = "CALM SWIM"
        case dive = "HEAVY DIVE"
        case surge = "FRANTIC SURGE"
    }

    struct SonarFish {
        var species: FishSpecies
        var x: Double // normalized 0.08..0.92
        var y: Double // normalized 0.12..0.72
        var vx: Double
        var vy: Double
        var phaseOffset: Double
        var isTarget: Bool
    }

    struct SonarRipple {
        var x: Double
        var y: Double
        var radius: Double
        var alpha: Double
        var color: Color
    }

    struct CatchEntry {
        var species: FishSpecies
        var weightKg: Double
        var points: Int
    }

    @Published var hudCatchCount: Int = 0
    @Published var hudTotalScore: Int = 0

    private var isActive: Bool = false
    private var lastTimestamp: TimeInterval = 0
    private var simTime: Double = 0
    private var sonarAngle: Double = 0

    private var phase: GamePhase = .readyToCast
    private var castCooldown: Double = 0.0
    private var castTimer: Double = 0.0
    private var lureStart: CGPoint = CGPoint(x: 0.5, y: 0.88)
    private var lureTarget: CGPoint = CGPoint(x: 0.5, y: 0.34)
    private var lurePos: CGPoint = CGPoint(x: 0.5, y: 0.88)

    private var fishes: [SonarFish] = []
    private var ripples: [SonarRipple] = []
    private var catches: [CatchEntry] = []
    private var totalScore: Int = 0
    private var lastCatchBannerText: String = ""

    // Waiting / Nibble / Bite state
    private var nibbleTimer: Double = 0
    private var nibblesRemaining: Int = 2
    private var biteWindowTimer: Double = 0
    private var activeTargetIndex: Int = 0

    // Fight state
    private var hookedSpecies: FishSpecies = .neonTrout
    private var hookedWeightKg: Double = 3.2
    private var fightState: FightState = .calm
    private var fightStateTimer: Double = 2.6
    private var initialDistanceM: Double = 30.0
    private var distanceM: Double = 30.0
    private var lineTension: Double = 0.2
    private var reelImpulseAccum: Double = 0.0
    private var smoothedReelRate: Double = 0.0
    private var ratchetClickAccum: Double = 0.0
    private var lastSurgeSplashTime: Double = -10.0
    private var postOutcomeTimer: Double = 0.0
    private var statusMessage: String = "FLICK CONTROLLER FORWARD OR PRESS ✕ TO CAST"

    // Input tracking
    private var prevButtons: UInt32 = 0
    private var prevR2: UInt8 = 0
    private var prevTouchActive: Bool = false
    private var prevTouchId: UInt8 = 0
    private var prevTouchY: Double = 0
    private var prevRightStickAngle: Double? = nil

    // Deferred hardware queue
    private var flushScheduled: Bool = false
    private var pendingHudSync: Bool = false
    private var pendingTriggers: (DsTriggerSpec, DsTriggerSpec)? = nil
    private var pendingLightbar: (UInt8, UInt8, UInt8)? = nil
    private var pendingPlayerLeds: UInt8? = nil
    private var pendingSfx: [(UInt8, Float, Float)] = []
    private var pendingRumble: (UInt8, UInt8, Int)? = nil

    private var lastSentLightbar: (UInt8, UInt8, UInt8) = (0, 0, 0)
    private var lastLightbarTxTime: Double = -10.0
    private var lastSentPlayerLeds: UInt8 = 0xFF
    private var lastSentFightTrigger: FightState? = nil

    func activate(store: ControllerStore) {
        isActive = true
        lastTimestamp = 0
        resetExpedition(store: store)
    }

    func deactivate() {
        isActive = false
        pendingTriggers = nil
        pendingLightbar = nil
        pendingPlayerLeds = nil
        pendingSfx.removeAll()
        pendingRumble = nil
    }

    func resetExpedition(store: ControllerStore) {
        catches.removeAll()
        totalScore = 0
        spawnAmbientFish()
        enterReadyToCast()
        pendingHudSync = true
        flushPendingEffects(to: store)
    }

    func castOrResetAction(store: ControllerStore) {
        if phase == .readyToCast {
            launchCast(rollDeg: 0, flickStrength: 1.0)
        } else {
            enterReadyToCast()
        }
        flushPendingEffects(to: store)
    }

    private func enterReadyToCast() {
        phase = .readyToCast
        castCooldown = 0.45
        lurePos = CGPoint(x: 0.5, y: 0.88)
        lineTension = 0.0
        distanceM = 0.0
        lastSentFightTrigger = nil
        statusMessage = "FLICK CONTROLLER FORWARD (GYRO) OR PRESS ✕ TO CAST LURE"

        // Clear target highlight and respawn any fish pulled near the boat back out into deep water
        for i in fishes.indices {
            if fishes[i].isTarget || fishes[i].y > 0.65 {
                let pool = FishSpecies.allCases
                fishes[i].species = pool.randomElement() ?? .neonTrout
                fishes[i].x = Double.random(in: 0.16...0.84)
                fishes[i].y = Double.random(in: 0.15...0.52)
                let dir: Double = Bool.random() ? 1.0 : -1.0
                fishes[i].vx = dir * Double.random(in: 0.035...0.085)
                fishes[i].vy = Double.random(in: -0.012...0.012)
            }
            fishes[i].isTarget = false
        }

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        pendingTriggers = (off, off)
        queueLightbar((12, 85, 225), force: true)
        queuePlayerLeds(0x00, force: true)
    }

    private func spawnAmbientFish() {
        fishes.removeAll()
        let pool: [FishSpecies] = [.neonTrout, .goldenKoi, .cyberMarlin, .neonTrout, .abyssalKraken]
        for (idx, sp) in pool.enumerated() {
            let x = Double.random(in: 0.16...0.84)
            let y = 0.16 + Double(idx) * 0.11
            let dir: Double = (idx % 2 == 0) ? 1.0 : -1.0
            fishes.append(
                SonarFish(
                    species: sp,
                    x: x,
                    y: y,
                    vx: dir * Double.random(in: 0.035...0.085),
                    vy: Double.random(in: -0.012...0.012),
                    phaseOffset: Double.random(in: 0...(2.0 * .pi)),
                    isTarget: false
                )
            )
        }
    }

    // MARK: - Tick (60-120 FPS)

    func tick(now: TimeInterval, input: DsInputState, imu: DsImuOutput, store: ControllerStore) {
        guard isActive else { return }

        let rawDt = lastTimestamp == 0 ? (1.0 / 60.0) : max(0.0, now - lastTimestamp)
        if lastTimestamp != 0 && rawDt < 0.0005 {
            return
        }
        lastTimestamp = now
        let dt = min(0.033, rawDt)
        simTime += dt
        sonarAngle = (sonarAngle + dt * 1.45).truncatingRemainder(dividingBy: 2.0 * .pi)

        let risingBtns = input.buttons & ~prevButtons
        prevButtons = input.buttons
        let prevR2Snapshot = prevR2
        prevR2 = input.r2

        if castCooldown > 0 {
            castCooldown = max(0, castCooldown - dt)
        }

        updateAmbientFish(dt: dt)
        updateRipples(dt: dt)

        switch phase {
        case .readyToCast:
            stepReadyToCast(input: input, imu: imu, risingBtns: risingBtns)
        case .casting:
            stepCasting(dt: dt)
        case .waitingForBite:
            stepWaitingForBite(dt: dt, risingBtns: risingBtns)
        case .biting:
            stepBiting(dt: dt, input: input, imu: imu, risingBtns: risingBtns, prevR2: prevR2Snapshot)
        case .fighting:
            stepFighting(dt: dt, input: input, imu: imu, prevR2: prevR2Snapshot)
        case .caughtBanner, .snappedBanner:
            postOutcomeTimer -= dt
            if postOutcomeTimer <= 0 || (risingBtns & UInt32(DS_BTN_CROSS)) != 0 {
                enterReadyToCast()
            }
        }

        if hasPendingWork {
            scheduleEffectsFlush(store: store)
        }
    }

    private func stepReadyToCast(input: DsInputState, imu: DsImuOutput, risingBtns: UInt32) {
        _ = input
        guard castCooldown <= 0 else { return }
        let imuFlick = imu.gyro_dps.0 > 130.0
        let btnCast = (risingBtns & UInt32(DS_BTN_CROSS)) != 0
        if imuFlick || btnCast {
            let flickPower = imuFlick ? min(1.25, Double(imu.gyro_dps.0) / 180.0) : 1.0
            launchCast(rollDeg: Double(imu.roll_deg), flickStrength: flickPower)
        }
    }

    private func launchCast(rollDeg: Double, flickStrength: Double) {
        phase = .casting
        castTimer = 0.0
        lureStart = CGPoint(x: 0.5, y: 0.88)
        let aimOffset = max(-0.28, min(0.28, -rollDeg / 90.0))
        let reach = max(0.22, min(0.54, 0.34 + 0.16 * flickStrength))
        lureTarget = CGPoint(x: 0.5 + aimOffset, y: 0.82 - reach)
        lurePos = lureStart
        statusMessage = "CASTING LURE INTO ABYSSAL SONAR ZONE..."

        queueSfx(UInt8(DS_EVT_BOW_RELEASE), intensity: 0.95, pan: Float(aimOffset * 1.4))
        queueLightbar((0, 210, 255), force: true)
    }

    private func stepCasting(dt: Double) {
        castTimer += dt
        let t = min(1.0, castTimer / 0.55)
        let ease = 1.0 - pow(1.0 - t, 2.0)
        lurePos = CGPoint(
            x: lureStart.x + (lureTarget.x - lureStart.x) * ease,
            y: lureStart.y + (lureTarget.y - lureStart.y) * ease
        )
        if t >= 1.0 {
            phase = .waitingForBite
            ripples.append(SonarRipple(x: lurePos.x, y: lurePos.y, radius: 4, alpha: 0.9, color: .cyan))
            queueSfx(UInt8(DS_EVT_ABS_PULSE), intensity: 0.55, pan: panForX(lurePos.x))
            queueRumble(left: 70, right: 95, durationMs: 55)

            // Pick a target fish weighted toward rarer deep catches when cast further out
            activeTargetIndex = pickNearestOrWeightedFish()
            for i in fishes.indices {
                fishes[i].isTarget = (i == activeTargetIndex)
            }
            nibblesRemaining = Int.random(in: 2...3)
            nibbleTimer = Double.random(in: 0.8...1.4)
            statusMessage = "SONAR LOCKED · WATCH & FEEL FOR SPATIAL NIBBLES..."
            queueLightbar((10, 130, 240), force: true)
        }
    }

    private func stepWaitingForBite(dt: Double, risingBtns: UInt32) {
        if (risingBtns & UInt32(DS_BTN_CIRCLE)) != 0 {
            enterReadyToCast()
            return
        }

        // Guide target fish gently toward lure
        if fishes.indices.contains(activeTargetIndex) {
            let dx = lurePos.x - fishes[activeTargetIndex].x
            let dy = lurePos.y - fishes[activeTargetIndex].y
            fishes[activeTargetIndex].vx = dx * 0.55
            fishes[activeTargetIndex].vy = dy * 0.55
        }

        nibbleTimer -= dt
        if nibbleTimer <= 0 {
            let fx = fishes.indices.contains(activeTargetIndex) ? fishes[activeTargetIndex].x : lurePos.x
            let pan = panForX(fx)
            if nibblesRemaining > 0 {
                nibblesRemaining -= 1
                nibbleTimer = Double.random(in: 0.65...1.05)
                ripples.append(SonarRipple(x: lurePos.x, y: lurePos.y, radius: 6, alpha: 0.85, color: .cyan))
                let nibbleEvt = (nibblesRemaining % 2 == 0) ? UInt8(DS_EVT_TOUCHPAD_CLICK) : UInt8(DS_EVT_SAFE_TUMBLER)
                queueSfx(nibbleEvt, intensity: 0.72, pan: pan)
                queueLightbar((0, 225, 255), force: true)
                statusMessage = "NIBBLE DETECTED! WAIT FOR FULL BITE..."
            } else {
                // BITE!!
                phase = .biting
                biteWindowTimer = 1.45
                ripples.append(SonarRipple(x: lurePos.x, y: lurePos.y, radius: 10, alpha: 1.0, color: .yellow))
                queueSfx(UInt8(DS_EVT_SAFE_TUMBLER), intensity: 1.0, pan: pan)
                queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.95, pan: pan)
                queueRumble(left: 120, right: 120, durationMs: 65)
                queueLightbar((255, 210, 25), force: true)
                statusMessage = "BITE!! JERK CONTROLLER UP OR PULL R2 TO HOOK!"
            }
        }
    }

    private func stepBiting(dt: Double, input: DsInputState, imu: DsImuOutput, risingBtns: UInt32, prevR2: UInt8) {
        biteWindowTimer -= dt
        let pulse = (Int((simTime * 16.0).rounded()) % 2) == 0
        queueLightbar(pulse ? (255, 225, 30) : (255, 115, 10))

        let jerkUp = imu.gyro_dps.0 < -105.0 || abs(imu.gyro_dps.0) > 140.0
        let r2Pulled = (input.r2 > 135 && prevR2 <= 135) || input.r2 > 165
        let crossHook = (risingBtns & UInt32(DS_BTN_CROSS)) != 0

        if jerkUp || r2Pulled || crossHook {
            hookTargetFish()
            return
        }

        if biteWindowTimer <= 0 {
            // Missed bite — reset nibbles so another fish bites without tedious recast
            phase = .waitingForBite
            nibblesRemaining = Int.random(in: 1...2)
            nibbleTimer = 1.2
            statusMessage = "SPOTTED ESCAPE! KEEP LURE IN WATER FOR NEXT BITE..."
            queueLightbar((12, 110, 220), force: true)
        }
    }

    private func hookTargetFish() {
        let species = fishes.indices.contains(activeTargetIndex) ? fishes[activeTargetIndex].species : .neonTrout
        hookedSpecies = species
        hookedWeightKg = Double.random(in: species.weightRangeKg)
        initialDistanceM = Double.random(in: species.startDistanceM)
        distanceM = initialDistanceM
        lineTension = 0.25
        reelImpulseAccum = 0
        smoothedReelRate = 0
        ratchetClickAccum = 0
        prevTouchActive = false
        prevRightStickAngle = nil
        lastSentFightTrigger = nil

        phase = .fighting
        enterFightState(.calm)

        let pan = panForX(lurePos.x)
        queueSfx(UInt8(DS_EVT_SAFE_PIN_LOCK), intensity: 1.0, pan: pan)
        queueRumble(left: 165, right: 195, durationMs: 105)
    }

    private func enterFightState(_ newState: FightState) {
        fightState = newState
        let aggr = hookedSpecies.aggression
        switch newState {
        case .calm:
            fightStateTimer = Double.random(in: 2.3...3.6) / max(0.8, aggr * 0.9)
            statusMessage = "\(hookedSpecies.rawValue.uppercased()) · CALM SWIM — REEL STEADILY!"
        case .dive:
            fightStateTimer = Double.random(in: 1.8...2.7) * aggr
            statusMessage = "\(hookedSpecies.rawValue.uppercased()) · HEAVY DIVE — PUSH THROUGH DRAG!"
        case .surge:
            fightStateTimer = Double.random(in: 1.4...2.2) * aggr
            statusMessage = "FRANTIC SURGE! EASE OFF REELING OR LINE WILL SNAP!"
        }

        if lastSentFightTrigger != newState {
            lastSentFightTrigger = newState
            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            let r2Spec: DsTriggerSpec
            switch newState {
            case .calm:
                r2Spec = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 1, p1: 9, p2: 2, p3: 5)
            case .dive:
                r2Spec = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_FEEDBACK), p0: 2, p1: 7)
            case .surge:
                r2Spec = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 1, p1: 6, p2: 26)
            }
            pendingTriggers = (off, r2Spec)
        }
    }

    private func stepFighting(dt: Double, input: DsInputState, imu: DsImuOutput, prevR2: UInt8) {
        // Alternate between Calm Swim, Heavy Dive, and Frantic Surge
        fightStateTimer -= dt
        if fightStateTimer <= 0 {
            let next: FightState
            switch fightState {
            case .calm:
                next = Double.random(in: 0...1) < 0.55 ? .dive : .surge
            case .dive:
                next = Double.random(in: 0...1) < 0.55 ? .surge : .calm
            case .surge:
                next = .calm
            }
            enterFightState(next)
        }

        // Surge water splash HD haptics
        if fightState == .surge && (simTime - lastSurgeSplashTime) >= 0.27 {
            lastSurgeSplashTime = simTime
            queueSfx(UInt8(DS_EVT_ABS_PULSE), intensity: 0.80, pan: panForX(lurePos.x))
        }

        // 1) Measure Reeling Effort:
        //    a) Swipe downward repeatedly on Touchpad (dy > 0)
        var frameReel = 0.0
        let t0 = input.touch.0
        if t0.active {
            let ty = Double(t0.y)
            if prevTouchActive && prevTouchId == t0.tracking_id {
                let dy = ty - prevTouchY
                if dy > 1.5 {
                    frameReel += dy / 920.0
                }
            }
            prevTouchActive = true
            prevTouchId = t0.tracking_id
            prevTouchY = ty
        } else {
            prevTouchActive = false
        }

        //    b) Rotate Right Stick
        let rx = (Double(input.rx) - 128.0) / 128.0
        let ry = (Double(input.ry) - 128.0) / 128.0
        if hypot(rx, ry) > 0.45 {
            let ang = atan2(ry, rx)
            if let prevAng = prevRightStickAngle {
                let dA = abs(wrapAnglePi(ang - prevAng))
                frameReel += dA / (2.0 * .pi) * 0.58
            }
            prevRightStickAngle = ang
        } else {
            prevRightStickAngle = nil
        }

        //    c) Pulse R2 gently (or hold □ as accessible fallback)
        if input.r2 > prevR2 && input.r2 > 45 {
            frameReel += Double(input.r2 - prevR2) / 255.0 * 0.36
        }
        if (input.buttons & UInt32(DS_BTN_SQUARE)) != 0 {
            frameReel += dt * 0.55
        }

        reelImpulseAccum += frameReel
        let instantRate = min(2.2, frameReel / max(0.001, dt))
        smoothedReelRate = smoothedReelRate * 0.80 + instantRate * 0.20

        // Reel ratchet click sound
        ratchetClickAccum += frameReel
        if ratchetClickAccum >= 0.18 {
            ratchetClickAccum = 0
            queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.42, pan: 0.25)
        }

        // Move hooked fish dramatically across sonar
        let fishSpeedX = fightState == .surge ? 0.55 : (fightState == .dive ? 0.25 : 0.18)
        let swimOsc = sin(simTime * (fightState == .surge ? 5.2 : 2.1)) * fishSpeedX
        lurePos.x = max(0.14, min(0.86, lurePos.x + swimOsc * dt))
        if fishes.indices.contains(activeTargetIndex) {
            fishes[activeTargetIndex].x = lurePos.x
            fishes[activeTargetIndex].y = lurePos.y
        }

        // Counter-steer tilt bonus (tilting rod slightly opposite fish X eases tension 15%)
        let fishSide = lurePos.x - 0.5
        let counterSteerRelief = (Double(imu.roll_deg) * fishSide < -4.0) ? 0.85 : 1.0

        // Distance & Line Tension dynamics
        let hardR2Pull = input.r2 > 165
        switch fightState {
        case .calm:
            distanceM -= smoothedReelRate * 10.5 * dt
            lineTension += (smoothedReelRate * 0.20 * counterSteerRelief - 0.34) * dt
        case .dive:
            distanceM += (1.9 * hookedSpecies.aggression - smoothedReelRate * 7.8) * dt
            let dragLoad = (smoothedReelRate * 0.44 + (hardR2Pull ? 0.14 : 0.04)) * counterSteerRelief
            lineTension += (dragLoad - 0.24) * dt
        case .surge:
            distanceM += (3.6 * hookedSpecies.aggression - smoothedReelRate * 4.0) * dt
            if smoothedReelRate > 0.16 || hardR2Pull {
                let surgeSpike = (0.58 + smoothedReelRate * 0.85) * hookedSpecies.aggression * counterSteerRelief
                lineTension += surgeSpike * dt
            } else {
                lineTension -= 0.48 * dt
            }
        }

        distanceM = max(0.0, min(initialDistanceM * 1.25, distanceM))
        lineTension = max(0.0, min(1.0, lineTension))

        // Map progress (distance) to lure Y on sonar (from lureTarget.y down to 0.84)
        let progress = max(0.0, min(1.0, 1.0 - (distanceM / initialDistanceM)))
        lurePos.y = lureTarget.y + (0.83 - lureTarget.y) * progress

        // 5 Player LEDs showing reel distance progress
        let ledCount = min(5, max(0, Int((progress * 5.0).rounded(.down))))
        let ledMask: UInt8 = ledCount == 0 ? 0x00 : UInt8((1 << ledCount) - 1)
        queuePlayerLeds(ledMask)

        // RGB Lightbar reflecting tension: Deep Blue -> Cyan -> Gold -> Flashing Red
        let rgb = tensionLightbarColor(tension: lineTension)
        queueLightbar(rgb)

        // Check Snap or Catch!
        if lineTension >= 1.0 {
            handleLineSnap()
        } else if distanceM <= 0.01 {
            handleFishCaught()
        }
    }

    private func handleLineSnap() {
        phase = .snappedBanner
        postOutcomeTimer = 2.4
        lastSentFightTrigger = nil
        statusMessage = "LINE SNAPPED! THE \(hookedSpecies.rawValue.uppercased()) BROKE FREE — PRESS ✕ TO RECAST"

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        pendingTriggers = (off, off)
        queueSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 1.0, pan: 0.0)
        queueRumble(left: 220, right: 220, durationMs: 165)
        queueLightbar((255, 20, 20), force: true)
        queuePlayerLeds(0x00, force: true)
    }

    private func handleFishCaught() {
        phase = .caughtBanner
        postOutcomeTimer = 3.0
        lastSentFightTrigger = nil

        let weightBonus = Int((hookedWeightKg * 12.0).rounded())
        let pts = hookedSpecies.baseScore + weightBonus
        totalScore += pts
        catches.insert(CatchEntry(species: hookedSpecies, weightKg: hookedWeightKg, points: pts), at: 0)
        if catches.count > 8 {
            catches.removeLast(catches.count - 8)
        }

        lastCatchBannerText = String(format: "%@ • %.1f kg (+%d PTS)", hookedSpecies.rawValue.uppercased(), hookedWeightKg, pts)
        statusMessage = "TROPHY CAUGHT: \(lastCatchBannerText)! PRESS ✕ TO CAST AGAIN"

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        pendingTriggers = (off, off)
        queueSfx(UInt8(DS_EVT_SAFE_VAULT_OPEN), intensity: 1.0, pan: 0.0)
        queueRumble(left: 160, right: 205, durationMs: 145)
        queueLightbar((255, 200, 35), force: true)
        queuePlayerLeds(0x1F, force: true)
        pendingHudSync = true
    }

    private func tensionLightbarColor(tension: Double) -> (UInt8, UInt8, UInt8) {
        if tension < 0.30 {
            let t = tension / 0.30
            return (10, UInt8(85 + 135 * t), 255)
        } else if tension < 0.72 {
            let t = (tension - 0.30) / 0.42
            return (UInt8(255 * t), UInt8(220 - 30 * t), UInt8(255 * (1.0 - t * 0.90)))
        } else {
            let flashHz = 8.0 + (tension - 0.72) * 28.0
            let on = (Int((simTime * flashHz).rounded()) % 2) == 0
            return on ? (255, 18, 18) : (75, 0, 0)
        }
    }

    private func updateAmbientFish(dt: Double) {
        for i in fishes.indices {
            if phase == .fighting && fishes[i].isTarget {
                continue
            }
            fishes[i].x += fishes[i].vx * dt
            fishes[i].y += fishes[i].vy * dt
            if fishes[i].x < 0.10 {
                fishes[i].x = 0.10
                fishes[i].vx = abs(fishes[i].vx)
            } else if fishes[i].x > 0.90 {
                fishes[i].x = 0.90
                fishes[i].vx = -abs(fishes[i].vx)
            }
            if fishes[i].y < 0.12 {
                fishes[i].y = 0.12
                fishes[i].vy = abs(fishes[i].vy)
            } else if fishes[i].y > 0.70 {
                fishes[i].y = 0.70
                fishes[i].vy = -abs(fishes[i].vy)
            }
        }
    }

    private func updateRipples(dt: Double) {
        for i in ripples.indices.reversed() {
            ripples[i].radius += dt * 78.0
            ripples[i].alpha -= dt * 0.95
            if ripples[i].alpha <= 0 {
                ripples.remove(at: i)
            }
        }
    }

    private func pickNearestOrWeightedFish() -> Int {
        guard !fishes.isEmpty else { return 0 }
        var bestIdx = 0
        var bestDist = Double.greatestFiniteMagnitude
        for (idx, f) in fishes.enumerated() {
            let d = hypot(f.x - lurePos.x, f.y - lurePos.y)
            if d < bestDist {
                bestDist = d
                bestIdx = idx
            }
        }
        return bestIdx
    }

    private func panForX(_ normX: Double) -> Float {
        Float(max(-1.0, min(1.0, (normX - 0.5) * 1.8)))
    }

    private func wrapAnglePi(_ angle: Double) -> Double {
        var a = angle
        while a > .pi { a -= 2.0 * .pi }
        while a < -.pi { a += 2.0 * .pi }
        return a
    }

    // MARK: - Deferred Effect Queue

    private var hasPendingWork: Bool {
        pendingHudSync
            || pendingTriggers != nil
            || pendingLightbar != nil
            || pendingPlayerLeds != nil
            || !pendingSfx.isEmpty
            || pendingRumble != nil
    }

    private func queueSfx(_ evt: UInt8, intensity: Float, pan: Float) {
        pendingSfx.append((evt, intensity, pan))
    }

    private func queueRumble(left: UInt8, right: UInt8, durationMs: Int) {
        pendingRumble = (left, right, durationMs)
    }

    private func queueLightbar(_ rgb: (UInt8, UInt8, UInt8), force: Bool = false) {
        if !force {
            let d = abs(Int(rgb.0) - Int(lastSentLightbar.0))
                + abs(Int(rgb.1) - Int(lastSentLightbar.1))
                + abs(Int(rgb.2) - Int(lastSentLightbar.2))
            if d < 10 && (simTime - lastLightbarTxTime) < 0.06 {
                return
            }
            if (simTime - lastLightbarTxTime) < 0.045 {
                return
            }
        }
        lastSentLightbar = rgb
        lastLightbarTxTime = simTime
        pendingLightbar = rgb
    }

    private func queuePlayerLeds(_ mask: UInt8, force: Bool = false) {
        if !force && mask == lastSentPlayerLeds {
            return
        }
        lastSentPlayerLeds = mask
        pendingPlayerLeds = mask
    }

    private func scheduleEffectsFlush(store: ControllerStore) {
        guard !flushScheduled else { return }
        flushScheduled = true
        Task { @MainActor [weak self, weak store] in
            guard let self else { return }
            self.flushScheduled = false
            guard self.isActive, let store else { return }
            self.flushPendingEffects(to: store)
        }
    }

    private func flushPendingEffects(to store: ControllerStore) {
        if pendingHudSync {
            pendingHudSync = false
            if hudCatchCount != catches.count { hudCatchCount = catches.count }
            if hudTotalScore != totalScore { hudTotalScore = totalScore }
        }
        if let trigs = pendingTriggers {
            pendingTriggers = nil
            store.setGameTriggers(l2: trigs.0, r2: trigs.1)
        }
        if let rgb = pendingLightbar {
            pendingLightbar = nil
            store.setGameLightbar(r: rgb.0, g: rgb.1, b: rgb.2)
        }
        if let mask = pendingPlayerLeds {
            pendingPlayerLeds = nil
            store.setGamePlayerLeds(mask)
        }
        if !pendingSfx.isEmpty {
            let list = pendingSfx
            pendingSfx.removeAll()
            for (evt, inten, pan) in list {
                store.playGameSfx(evt, intensity: inten, pan: pan)
            }
        }
        if let r = pendingRumble {
            pendingRumble = nil
            store.pulseGameRumble(left: r.0, right: r.1, durationMs: r.2)
        }
    }

    // MARK: - Canvas Rendering

    func render(in ctx: inout GraphicsContext, size: CGSize, input: DsInputState, imu: DsImuOutput) {
        let sideW: CGFloat = min(340, max(265, size.width * 0.29))
        let sonarRect = CGRect(x: 16, y: 58, width: size.width - sideW - 40, height: size.height - 74)
        let sideRect = CGRect(x: size.width - sideW - 14, y: 58, width: sideW, height: size.height - 74)

        drawStatusStrip(in: &ctx, size: size, imu: imu)
        drawSonarRadar(in: &ctx, rect: sonarRect)
        drawSideTelemetryAndTrophyTable(in: &ctx, rect: sideRect, input: input)
    }

    private func drawStatusStrip(in ctx: inout GraphicsContext, size: CGSize, imu: DsImuOutput) {
        let strip = CGRect(x: 16, y: 12, width: size.width - 32, height: 36)
        let path = RoundedRectangle(cornerRadius: 10, style: .continuous).path(in: strip)
        ctx.fill(path, with: .color(Color.black.opacity(0.45)))
        ctx.stroke(path, with: .color(.cyan.opacity(0.25)), lineWidth: 1)

        let badgeColor: Color = phase == .biting ? .yellow : (phase == .fighting && fightState == .surge ? .red : .cyan)
        let msg = Text(statusMessage)
            .font(.system(size: 11, weight: .black, design: .monospaced))
            .foregroundColor(badgeColor)
        ctx.draw(ctx.resolve(msg), at: CGPoint(x: strip.minX + 14, y: strip.midY), anchor: .leading)

        let gyroTxt = Text(String(format: "GYRO PITCH %+04.0f°/s", imu.gyro_dps.0))
            .font(.system(size: 10, weight: .bold, design: .monospaced))
            .foregroundColor(abs(imu.gyro_dps.0) > 125 ? .yellow : .secondary)
        ctx.draw(ctx.resolve(gyroTxt), at: CGPoint(x: strip.maxX - 14, y: strip.midY), anchor: .trailing)
    }

    private func drawSonarRadar(in ctx: inout GraphicsContext, rect: CGRect) {
        let panelPath = RoundedRectangle(cornerRadius: 16, style: .continuous).path(in: rect)
        ctx.fill(
            panelPath,
            with: .radialGradient(
                Gradient(colors: [Color(red: 0.02, green: 0.12, blue: 0.20), Color(red: 0.01, green: 0.04, blue: 0.09)]),
                center: CGPoint(x: rect.midX, y: rect.maxY - 24),
                startRadius: 20,
                endRadius: max(rect.width, rect.height)
            )
        )
        ctx.stroke(panelPath, with: .color(.cyan.opacity(0.28)), lineWidth: 1.5)

        ctx.drawLayer { layer in
            layer.clip(to: panelPath)

            let origin = CGPoint(x: rect.midX, y: rect.minY + rect.height * 0.88)
            let maxRingR = max(rect.width, rect.height) * 0.95

            // Concentric sonar range rings
            for ringIdx in 1...5 {
                let r = maxRingR * CGFloat(ringIdx) / 5.0
                let ringRect = CGRect(x: origin.x - r, y: origin.y - r, width: r * 2, height: r * 2)
                layer.stroke(Path(ellipseIn: ringRect), with: .color(.cyan.opacity(0.14)), lineWidth: 1)

                let depthLabel = Text("\(ringIdx * 12)m")
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .foregroundColor(.cyan.opacity(0.45))
                layer.draw(layer.resolve(depthLabel), at: CGPoint(x: origin.x + 6, y: origin.y - r + 10), anchor: .leading)
            }

            // Rotating sonar sweep beam
            let sweepAngle = -Double.pi * 0.5 + sin(sonarAngle) * 1.15
            var wedge = Path()
            wedge.move(to: origin)
            wedge.addArc(
                center: origin,
                radius: maxRingR,
                startAngle: .radians(sweepAngle - 0.24),
                endAngle: .radians(sweepAngle),
                clockwise: false
            )
            wedge.closeSubpath()
            layer.fill(wedge, with: .color(.cyan.opacity(0.09)))

            var beam = Path()
            beam.move(to: origin)
            beam.addLine(to: CGPoint(x: origin.x + cos(sweepAngle) * maxRingR, y: origin.y + sin(sweepAngle) * maxRingR))
            layer.stroke(beam, with: .color(.cyan.opacity(0.55)), lineWidth: 1.8)

            // Sonar ripples
            for rip in ripples {
                let pt = CGPoint(x: rect.minX + rip.x * rect.width, y: rect.minY + rip.y * rect.height)
                let rr = CGRect(x: pt.x - rip.radius, y: pt.y - rip.radius, width: rip.radius * 2, height: rip.radius * 2)
                layer.stroke(Path(ellipseIn: rr), with: .color(rip.color.opacity(max(0, rip.alpha))), lineWidth: 2)
            }

            // Swimming fish silhouettes
            for fish in fishes {
                if phase == .fighting && !fish.isTarget { continue }
                let fp = CGPoint(x: rect.minX + fish.x * rect.width, y: rect.minY + fish.y * rect.height)
                let heading = fish.vx >= 0 ? 1.0 : -1.0
                drawFishSilhouette(in: &layer, at: fp, species: fish.species, dir: heading, highlighted: fish.isTarget && phase != .readyToCast)
            }

            // Fishing line + glowing lure
            let lureScreen = CGPoint(x: rect.minX + lurePos.x * rect.width, y: rect.minY + lurePos.y * rect.height)
            if phase != .readyToCast {
                var linePath = Path()
                linePath.move(to: origin)
                let jitter: CGFloat = (phase == .fighting && fightState == .surge) ? CGFloat(sin(simTime * 50.0) * 6.0) : 0
                let midCtrl = CGPoint(
                    x: (origin.x + lureScreen.x) * 0.5 + jitter,
                    y: (origin.y + lureScreen.y) * 0.5 + (phase == .fighting ? 0 : 18)
                )
                linePath.addQuadCurve(to: lureScreen, control: midCtrl)

                let lineColor: Color = phase == .fighting
                    ? (lineTension > 0.72 ? .red : (lineTension > 0.35 ? .yellow : .cyan))
                    : .cyan.opacity(0.75)
                layer.stroke(linePath, with: .color(lineColor), lineWidth: phase == .fighting ? 2.6 : 1.6)

                // Lure glow
                let lureR: CGFloat = phase == .biting ? 12 : 7
                let lr = CGRect(x: lureScreen.x - lureR, y: lureScreen.y - lureR, width: lureR * 2, height: lureR * 2)
                layer.fill(Path(ellipseIn: lr), with: .color((phase == .biting ? Color.yellow : Color.cyan).opacity(0.35)))
                layer.fill(Path(ellipseIn: CGRect(x: lureScreen.x - 4, y: lureScreen.y - 4, width: 8, height: 8)), with: .color(.white))
            }

            // Boat / Pier Radar Origin Marker
            var boat = Path()
            boat.move(to: CGPoint(x: origin.x - 20, y: origin.y + 8))
            boat.addLine(to: CGPoint(x: origin.x, y: origin.y - 10))
            boat.addLine(to: CGPoint(x: origin.x + 20, y: origin.y + 8))
            boat.closeSubpath()
            layer.fill(boat, with: .color(.cyan))

            // Big centered alert banner for BITE / CATCH / SNAP
            if phase == .biting {
                drawCenterAlert(in: &layer, rect: rect, title: "BITE!!", sub: "JERK CONTROLLER UP OR PULL R2!", color: .yellow)
            } else if phase == .caughtBanner {
                drawCenterAlert(in: &layer, rect: rect, title: "TROPHY CAUGHT!", sub: lastCatchBannerText, color: .green)
            } else if phase == .snappedBanner {
                drawCenterAlert(in: &layer, rect: rect, title: "LINE SNAPPED!", sub: "Eased too late during Frantic Surge — Press ✕", color: .red)
            }
        }
    }

    private func drawFishSilhouette(in ctx: inout GraphicsContext, at pt: CGPoint, species: FishSpecies, dir: Double, highlighted: Bool) {
        let wag = sin(simTime * 7.0 + pt.x * 0.05) * 4.0
        let col = species.accent
        let scale: CGFloat = species == .abyssalKraken ? 1.35 : (species == .cyberMarlin ? 1.18 : 0.92)

        var path = Path()
        if species == .abyssalKraken {
            // Bioluminescent Kraken mantle + tentacles
            path.addEllipse(in: CGRect(x: -14 * scale, y: -9 * scale, width: 22 * scale, height: 18 * scale))
            for t in -1...1 {
                let ty = CGFloat(t) * 5.0 * scale
                path.move(to: CGPoint(x: -10 * scale * dir, y: ty))
                path.addLine(to: CGPoint(x: -26 * scale * dir, y: ty + CGFloat(wag) * 0.7))
            }
        } else {
            // Streamlined Cyber Fish
            path.move(to: CGPoint(x: 16 * scale * dir, y: 0))
            path.addQuadCurve(to: CGPoint(x: -12 * scale * dir, y: 0), control: CGPoint(x: 2 * scale * dir, y: -11 * scale))
            path.addLine(to: CGPoint(x: -21 * scale * dir, y: -7 * scale + CGFloat(wag)))
            path.addLine(to: CGPoint(x: -21 * scale * dir, y: 7 * scale + CGFloat(wag)))
            path.addLine(to: CGPoint(x: -12 * scale * dir, y: 0))
            path.addQuadCurve(to: CGPoint(x: 16 * scale * dir, y: 0), control: CGPoint(x: 2 * scale * dir, y: 11 * scale))
        }

        let placed = path.applying(CGAffineTransform(translationX: pt.x, y: pt.y))
        ctx.fill(placed, with: .color(col.opacity(highlighted ? 0.62 : 0.30)))
        ctx.stroke(placed, with: .color(col.opacity(highlighted ? 1.0 : 0.72)), lineWidth: highlighted ? 1.8 : 1.1)
    }

    private func drawCenterAlert(in ctx: inout GraphicsContext, rect: CGRect, title: String, sub: String, color: Color) {
        let box = CGRect(x: rect.midX - 185, y: rect.midY - 48, width: 370, height: 96)
        let boxPath = RoundedRectangle(cornerRadius: 14, style: .continuous).path(in: box)
        ctx.fill(boxPath, with: .color(Color.black.opacity(0.78)))
        ctx.stroke(boxPath, with: .color(color), lineWidth: 2)

        let t = Text(title).font(.system(size: 24, weight: .black, design: .rounded)).foregroundColor(color)
        ctx.draw(ctx.resolve(t), at: CGPoint(x: box.midX, y: box.midY - 14), anchor: .center)

        let s = Text(sub).font(.system(size: 11, weight: .bold, design: .monospaced)).foregroundColor(.white)
        ctx.draw(ctx.resolve(s), at: CGPoint(x: box.midX, y: box.midY + 20), anchor: .center)
    }

    private func drawSideTelemetryAndTrophyTable(in ctx: inout GraphicsContext, rect: CGRect, input: DsInputState) {
        let panelPath = RoundedRectangle(cornerRadius: 14, style: .continuous).path(in: rect)
        ctx.fill(panelPath, with: .color(Color.black.opacity(0.45)))
        ctx.stroke(panelPath, with: .color(.white.opacity(0.12)), lineWidth: 1)

        // 1) Active Fight Telemetry + Line Tension Meter
        let hdr = Text("REEL TELEMETRY & LINE TENSION")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.cyan)
        ctx.draw(ctx.resolve(hdr), at: CGPoint(x: rect.minX + 14, y: rect.minY + 18), anchor: .leading)

        let stateCol: Color = fightState == .surge ? .red : (fightState == .dive ? .orange : .green)
        let stateLbl = phase == .fighting ? fightState.rawValue : (phase == .biting ? "BITE WINDOW" : "STANDBY")
        let stText = Text(stateLbl)
            .font(.system(size: 13, weight: .black, design: .monospaced))
            .foregroundColor(phase == .fighting ? stateCol : .secondary)
        ctx.draw(ctx.resolve(stText), at: CGPoint(x: rect.minX + 14, y: rect.minY + 40), anchor: .leading)

        let distTxt = Text(phase == .fighting ? String(format: "%.1fm OUT", distanceM) : "--.-m")
            .font(.system(size: 13, weight: .black, design: .monospaced))
            .foregroundColor(.white)
        ctx.draw(ctx.resolve(distTxt), at: CGPoint(x: rect.maxX - 14, y: rect.minY + 40), anchor: .trailing)

        // Line Tension Meter
        let tensRect = CGRect(x: rect.minX + 14, y: rect.minY + 58, width: rect.width - 28, height: 14)
        ctx.fill(RoundedRectangle(cornerRadius: 7).path(in: tensRect), with: .color(.white.opacity(0.08)))
        let tensCol: Color = lineTension > 0.72 ? .red : (lineTension > 0.35 ? .yellow : .cyan)
        let tensFill = CGRect(x: tensRect.minX, y: tensRect.minY, width: tensRect.width * CGFloat(lineTension), height: 14)
        ctx.fill(RoundedRectangle(cornerRadius: 7).path(in: tensFill), with: .color(tensCol))
        ctx.stroke(RoundedRectangle(cornerRadius: 7).path(in: tensRect), with: .color(.white.opacity(0.2)), lineWidth: 1)

        let tensPct = Text(String(format: "TENSION: %3.0f%%  •  R2 DRAG: %d", lineTension * 100.0, input.r2))
            .font(.system(size: 9, weight: .bold, design: .monospaced))
            .foregroundColor(lineTension > 0.72 ? .red : .secondary)
        ctx.draw(ctx.resolve(tensPct), at: CGPoint(x: rect.minX + 14, y: rect.minY + 84), anchor: .leading)

        // 5 Player LEDs Reel Progress Bar
        let prog = (phase == .fighting && initialDistanceM > 0) ? max(0, min(1, 1.0 - distanceM / initialDistanceM)) : (phase == .caughtBanner ? 1.0 : 0.0)
        let ledsOn = min(5, max(0, Int((prog * 5.0).rounded(.down))))
        let ledY = rect.minY + 106
        let ledSpacing: CGFloat = 22
        let ledStartX = rect.midX - 2.0 * ledSpacing
        for i in 0..<5 {
            let on = i < ledsOn
            let lr = CGRect(x: ledStartX + CGFloat(i) * ledSpacing - 7, y: ledY, width: 14, height: 6)
            ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: lr), with: .color(on ? .white : .white.opacity(0.14)))
        }

        // 2) Trophy Catch Species Reference & Recent Haul Ledger
        let refY = rect.minY + 132
        let refHdr = Text("SONAR SPECIES & TROPHY HAUL")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.yellow)
        ctx.draw(ctx.resolve(refHdr), at: CGPoint(x: rect.minX + 14, y: refY), anchor: .leading)

        for (idx, sp) in FishSpecies.allCases.enumerated() {
            let y = refY + 20 + CGFloat(idx) * 22
            let dot = CGRect(x: rect.minX + 14, y: y - 4, width: 8, height: 8)
            ctx.fill(Path(ellipseIn: dot), with: .color(sp.accent))
            let spName = Text(sp.rawValue)
                .font(.system(size: 10, weight: .bold))
                .foregroundColor(.white.opacity(0.88))
            ctx.draw(ctx.resolve(spName), at: CGPoint(x: rect.minX + 28, y: y), anchor: .leading)
            let spVal = Text("+\(sp.baseScore)")
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .foregroundColor(sp.accent)
            ctx.draw(ctx.resolve(spVal), at: CGPoint(x: rect.maxX - 14, y: y), anchor: .trailing)
        }

        let logStart = refY + 114
        let logHdr = Text("RECENT TROPHY CATCHES")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.secondary)
        ctx.draw(ctx.resolve(logHdr), at: CGPoint(x: rect.minX + 14, y: logStart), anchor: .leading)

        if catches.isEmpty {
            let emptyTxt = Text("Cast your line and reel in your first catch!")
                .font(.system(size: 10))
                .foregroundColor(.secondary)
            ctx.draw(ctx.resolve(emptyTxt), at: CGPoint(x: rect.minX + 14, y: logStart + 24), anchor: .leading)
        } else {
            let maxRows = min(catches.count, max(1, Int((rect.maxY - logStart - 22) / 26)))
            for i in 0..<maxRows {
                let entry = catches[i]
                let ry = logStart + 18 + CGFloat(i) * 26
                let rowR = CGRect(x: rect.minX + 12, y: ry, width: rect.width - 24, height: 22)
                ctx.fill(RoundedRectangle(cornerRadius: 6).path(in: rowR), with: .color(Color.white.opacity(0.05)))
                let nameT = Text(entry.species.rawValue)
                    .font(.system(size: 10, weight: .bold))
                    .foregroundColor(entry.species.accent)
                ctx.draw(ctx.resolve(nameT), at: CGPoint(x: rowR.minX + 8, y: rowR.midY), anchor: .leading)

                let wtT = Text(String(format: "%.1f kg · +%d", entry.weightKg, entry.points))
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundColor(.white)
                ctx.draw(ctx.resolve(wtT), at: CGPoint(x: rowR.maxX - 8, y: rowR.midY), anchor: .trailing)
            }
        }
    }
}
