import SwiftUI
import CDualSenseCore

/// Vault Safecracker Heist: Touchpad Circular Dial + 10-Zone R2 Mechanical Detent + Tumbler Haptics.
public struct SafecrackerGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var engine = SafecrackerEngine()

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
                    engine.render(in: &ctx, size: size, input: input)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(
                    LinearGradient(
                        colors: [
                            Color(red: 0.03, green: 0.04, blue: 0.08),
                            Color(red: 0.05, green: 0.07, blue: 0.13)
                        ],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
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
                Image(systemName: "lock.rotation")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundColor(.amberGlow)
                VStack(alignment: .leading, spacing: 1) {
                    Text("VAULT SAFECRACKER HEIST")
                        .font(.system(size: 13, weight: .black, design: .rounded))
                    Text("Stage 1: Touchpad / L-Stick Dial  •  Stage 2: 10-Zone R2 Mechanical Detent + ✕ / R1")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundColor(.secondary)
                }
            }

            Spacer()

            HStack(spacing: 12) {
                statPill(label: "VAULT", value: "LVL \(engine.hudLevel)", color: .amberGlow)
                statPill(label: "CRACKED", value: "\(engine.hudVaultsCracked)", color: .green)
                statPill(label: "SCORE", value: "\(engine.hudScore)", color: .cyan)
            }

            Button {
                engine.togglePause(store: store)
            } label: {
                Label(engine.isPaused ? "Resume" : "Pause", systemImage: engine.isPaused ? "play.fill" : "pause.fill")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Button {
                engine.startNewHeist(store: store)
            } label: {
                Label("New Heist", systemImage: "arrow.counterclockwise")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(.orange)
            .controlSize(.small)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color(red: 0.045, green: 0.055, blue: 0.095))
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

private extension Color {
    static let amberGlow = Color(red: 1.0, green: 0.72, blue: 0.18)
}

// MARK: - Safecracker Game Engine (@MainActor, 60-120 FPS)

@MainActor
private final class SafecrackerEngine: ObservableObject {

    enum Stage {
        case dialing
        case detentProbing
        case vaultCelebration
        case alarmBusted
    }

    struct SparkParticle {
        var x: Double
        var y: Double
        var vx: Double
        var vy: Double
        var life: Double
        var maxLife: Double
        var color: Color
        var size: Double
    }

    // Discrete SwiftUI header state (updated only on event changes via async Task)
    @Published var isPaused: Bool = false
    @Published var hudLevel: Int = 1
    @Published var hudVaultsCracked: Int = 0
    @Published var hudScore: Int = 0

    // Real-time engine state (mutated cleanly on @MainActor, rendered in Canvas)
    private var isActive: Bool = false
    private var lastTimestamp: TimeInterval = 0
    private var simTime: Double = 0

    private var stage: Stage = .dialing
    private var vaultLevel: Int = 1
    private var vaultsCracked: Int = 0
    private var score: Int = 0
    private var timeRemaining: Double = 60.0
    private let maxVaultTime: Double = 60.0

    private var pinDialTargets: [Int] = [25, 68, 42]
    private var pinDetentZones: [Int] = [3, 7, 5]
    private var currentPinIndex: Int = 0

    // Stage 1 dial state
    private var dialContinuous: Double = 0.0
    private var dialTick: Int = 0
    private var dialClickAccum: Double = 0.0
    private var dialHoldProgress: Double = 0.0
    private var lastWarmPingTime: Double = -10.0
    private var prevTouchActive: Bool = false
    private var prevTouchTrackId: UInt8 = 0
    private var prevTouchAngle: Double? = nil
    private var prevStickAngle: Double? = nil
    private var dialVelocityVis: Double = 0.0
    private var activeTouchNorm: CGPoint? = nil

    // Stage 2 R2 detent state
    private var currentR2Zone: Int = 0
    private var prevR2Zone: Int = -1
    private var stage2GraceTimer: Double = 0.0
    private var wrongPickTimer: Double = 0.0

    // Celebration / FX state
    private var celebrationTimer: Double = 0.0
    private var boltRetract: Double = 0.0
    private var shockwaveRadius: Double = 0.0
    private var shockwaveAlpha: Double = 0.0
    private var particles: [SparkParticle] = []
    private var statusBanner: String = "SPIN TOUCHPAD OR LEFT STICK TO FIND TUMBLER"

    // Edge tracking
    private var prevButtons: UInt32 = 0
    private var prevDpad: UInt8 = 8

    // Queued hardware effects (flushed post-view-update via Task)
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
    private var lastSentR2ZoneTarget: Int = -1

    func activate(store: ControllerStore) {
        isActive = true
        lastTimestamp = 0
        startNewHeist(store: store)
    }

    func deactivate() {
        isActive = false
        pendingTriggers = nil
        pendingLightbar = nil
        pendingPlayerLeds = nil
        pendingSfx.removeAll()
        pendingRumble = nil
    }

    func togglePause(store: ControllerStore) {
        isPaused.toggle()
        if isPaused {
            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            store.setGameTriggers(l2: off, r2: off)
        } else {
            restoreStageTrigger(store: store)
        }
    }

    func startNewHeist(store: ControllerStore) {
        isPaused = false
        vaultLevel = 1
        vaultsCracked = 0
        score = 0
        setupVault(level: 1, resetDialPosition: true)
        syncHudNow()
        flushPendingEffects(to: store)
    }

    private func setupVault(level: Int, resetDialPosition: Bool) {
        vaultLevel = level
        currentPinIndex = 0
        timeRemaining = maxVaultTime
        stage = .dialing
        dialHoldProgress = 0
        boltRetract = 0
        celebrationTimer = 0
        wrongPickTimer = 0
        particles.removeAll()

        if resetDialPosition {
            dialContinuous = 0
            dialTick = 0
            dialClickAccum = 0
        }

        // Generate 3 well-spaced dial numbers & R2 detent zones
        var dials: [Int] = []
        var refDial = dialTick
        for _ in 0..<3 {
            var candidate = Int.random(in: 0..<100)
            var guardCount = 0
            while circularDialDist(candidate, refDial) < 16 && guardCount < 25 {
                candidate = Int.random(in: 0..<100)
                guardCount += 1
            }
            dials.append(candidate)
            refDial = candidate
        }
        pinDialTargets = dials

        var detents: [Int] = []
        for idx in 0..<3 {
            var z = Int.random(in: 2...8)
            if idx > 0 && z == detents[idx - 1] {
                z = 2 + ((z - 2 + Int.random(in: 1...6)) % 7)
            }
            detents.append(z)
        }
        pinDetentZones = detents
        prevR2Zone = -1
        statusBanner = "PIN 1/3 · SLIDE TOUCHPAD IN A CIRCLE TO FIND DIAL NUMBER"

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        pendingTriggers = (off, off)
        lastSentR2ZoneTarget = -1
        queuePlayerLeds(0x00, force: true)
        queueLightbar((15, 110, 255), force: true)
        pendingHudSync = true
    }

    private func restoreStageTrigger(store: ControllerStore) {
        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        if stage == .detentProbing {
            let zone = pinDetentZones[min(2, currentPinIndex)]
            let detent = makeDetentSpec(targetZone: zone)
            store.setGameTriggers(l2: off, r2: detent)
        } else {
            store.setGameTriggers(l2: off, r2: off)
        }
    }

    // MARK: - Main Frame Tick (60-120 FPS)

    func tick(now: TimeInterval, input: DsInputState, imu: DsImuOutput, store: ControllerStore) {
        _ = imu
        guard isActive else { return }

        let rawDt = lastTimestamp == 0 ? (1.0 / 60.0) : max(0.0, now - lastTimestamp)
        if lastTimestamp != 0 && rawDt < 0.0005 {
            return
        }
        lastTimestamp = now
        let dt = min(0.033, rawDt)

        let risingBtns = input.buttons & ~prevButtons
        prevButtons = input.buttons

        // OPTIONS toggles pause
        if (risingBtns & UInt32(DS_BTN_OPTIONS)) != 0 {
            let nextPause = !isPaused
            Task { @MainActor [weak self, weak store] in
                guard let self, let store, self.isActive else { return }
                if self.isPaused != nextPause {
                    self.togglePause(store: store)
                }
            }
            return
        }

        if isPaused {
            return
        }

        simTime += dt
        updateParticles(dt: dt)
        if wrongPickTimer > 0 {
            wrongPickTimer = max(0, wrongPickTimer - dt)
        }
        if shockwaveAlpha > 0 {
            shockwaveRadius += dt * 360.0
            shockwaveAlpha = max(0, shockwaveAlpha - dt * 1.4)
        }

        switch stage {
        case .dialing:
            stepCountdown(dt: dt)
            if stage == .dialing {
                stepDialing(dt: dt, input: input, risingBtns: risingBtns)
            }
        case .detentProbing:
            stepCountdown(dt: dt)
            if stage == .detentProbing {
                stepDetentProbing(dt: dt, input: input, risingBtns: risingBtns)
            }
        case .vaultCelebration:
            stepCelebration(dt: dt)
        case .alarmBusted:
            stepAlarmBusted(risingBtns: risingBtns)
        }

        if hasPendingWork {
            scheduleEffectsFlush(store: store)
        }
    }

    private func stepCountdown(dt: Double) {
        timeRemaining = max(0, timeRemaining - dt)
        if timeRemaining <= 0 {
            stage = .alarmBusted
            statusBanner = "HEIST TIME EXPIRED! PRESS ✕ OR NEW HEIST TO RETRY"
            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            pendingTriggers = (off, off)
            lastSentR2ZoneTarget = -1
            queueSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 1.0, pan: 0.0)
            queueRumble(left: 210, right: 210, durationMs: 180)
            queueLightbar((255, 25, 25), force: true)
            queuePlayerLeds(0x00, force: true)
        }
    }

    private func stepDialing(dt: Double, input: DsInputState, risingBtns: UInt32) {
        var deltaTicks: Double = 0.0

        // 1) Touchpad circular gesture around pad center (960, 540)
        let t0 = input.touch.0
        if t0.active {
            let nx = (Double(t0.x) - 960.0) / 540.0
            let ny = (Double(t0.y) - 540.0) / 540.0
            activeTouchNorm = CGPoint(x: Double(t0.x) / 1920.0, y: Double(t0.y) / 1080.0)
            let radius = hypot(nx, ny)
            let sameFinger = prevTouchActive && (prevTouchTrackId == t0.tracking_id)

            if radius > 0.11 {
                let angle = atan2(ny, nx)
                if sameFinger, let prevA = prevTouchAngle {
                    let dA = wrapAnglePi(angle - prevA)
                    deltaTicks += (dA / (2.0 * .pi)) * 100.0
                }
                prevTouchAngle = angle
            } else {
                prevTouchAngle = nil
            }
            prevTouchActive = true
            prevTouchTrackId = t0.tracking_id
        } else {
            prevTouchActive = false
            prevTouchAngle = nil
            activeTouchNorm = nil
        }

        // 2) Left stick circular rotation
        let lx = (Double(input.lx) - 128.0) / 128.0
        let ly = (Double(input.ly) - 128.0) / 128.0
        if hypot(lx, ly) > 0.45 {
            let angle = atan2(ly, lx)
            if let prevS = prevStickAngle {
                let dA = wrapAnglePi(angle - prevS)
                deltaTicks += (dA / (2.0 * .pi)) * 100.0
            }
            prevStickAngle = angle
        } else {
            prevStickAngle = nil
        }

        // 3) Subtle D-pad left/right fine nudge fallback
        if input.dpad != prevDpad {
            if input.dpad == 2 { deltaTicks += 1.0 }
            if input.dpad == 6 { deltaTicks -= 1.0 }
        }
        prevDpad = input.dpad

        if abs(deltaTicks) > 0.0001 {
            dialContinuous = (dialContinuous + deltaTicks).truncatingRemainder(dividingBy: 100.0)
            if dialContinuous < 0 { dialContinuous += 100.0 }
            dialVelocityVis = dialVelocityVis * 0.65 + (deltaTicks / max(0.001, dt)) * 0.35
            dialClickAccum += deltaTicks
        } else {
            dialVelocityVis *= 0.88
        }

        dialTick = Int(dialContinuous.rounded()) % 100
        let target = pinDialTargets[currentPinIndex]
        let signedDiff = signedDialDiff(target: target, current: dialTick)
        let absDist = abs(signedDiff)

        // Emit micro-click every 2 ticks
        if abs(dialClickAccum) >= 2.0 {
            let steps = Int(abs(dialClickAccum) / 2.0)
            dialClickAccum -= Double(steps * 2) * (dialClickAccum >= 0 ? 1.0 : -1.0)
            let proximityBoost = absDist <= 4 ? Float(0.82) : (absDist <= 12 ? Float(0.60) : Float(0.42))
            let pan = max(-0.85, min(0.85, Float(signedDiff) / 22.0))
            queueSfx(UInt8(DS_EVT_SAFE_TUMBLER), intensity: proximityBoost, pan: pan)
        }

        // Within ±4 of target: directional warm haptic pings + blue -> amber -> emerald lightbar
        if absDist <= 4 && absDist > 1 {
            if simTime - lastWarmPingTime >= 0.19 {
                lastWarmPingTime = simTime
                let dirPan: Float = signedDiff < 0 ? -0.7 : 0.7
                queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.78, pan: dirPan)
            }
        }

        let onDialTarget = (absDist <= 1)
        if onDialTarget {
            if dialHoldProgress == 0 {
                queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.95, pan: 0.0)
            }
            dialHoldProgress = min(0.4, dialHoldProgress + dt)
            statusBanner = "PIN \(currentPinIndex + 1)/3 · SWEET SPOT! HOLD 0.4s OR PRESS ✕"
        } else {
            dialHoldProgress = max(0, dialHoldProgress - dt * 1.4)
            if absDist <= 4 {
                statusBanner = "PIN \(currentPinIndex + 1)/3 · WARM SIGNAL (±4) — FINE TUNE DIAL"
            } else {
                statusBanner = "PIN \(currentPinIndex + 1)/3 · SLIDE TOUCHPAD OR L-STICK TO SPIN DIAL"
            }
        }

        // Lightbar color: Blue -> Amber -> Pulsing Emerald
        let rgb: (UInt8, UInt8, UInt8)
        if onDialTarget {
            let pulse = 0.55 + 0.45 * sin(simTime * 14.0)
            rgb = (UInt8(15 * pulse), UInt8(160 + 95 * pulse), UInt8(85 + 45 * pulse))
        } else if absDist <= 4 {
            let hot = Double(5 - absDist) / 4.0
            rgb = (UInt8(180 + 75 * hot), UInt8(135 + 45 * hot), UInt8(25 * (1.0 - hot)))
        } else if absDist <= 14 {
            let t = Double(14 - absDist) / 10.0
            rgb = (UInt8(20 + 180 * t), UInt8(110 + 40 * t), UInt8(255 * (1.0 - t * 0.85)))
        } else {
            rgb = (15, 110, 255)
        }
        queueLightbar(rgb)

        let confirmCross = (risingBtns & UInt32(DS_BTN_CROSS)) != 0
        if dialHoldProgress >= 0.4 || (confirmCross && absDist <= 2) {
            enterStage2Detent()
        }
    }

    private func enterStage2Detent() {
        stage = .detentProbing
        stage2GraceTimer = 0.18
        prevR2Zone = -1
        let targetZone = pinDetentZones[currentPinIndex]
        statusBanner = "STAGE 2 · SQUEEZE R2 SLOWLY TO FEEL DETENT NOTCH, THEN PRESS ✕ OR R1"

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        let detent = makeDetentSpec(targetZone: targetZone)
        pendingTriggers = (off, detent)
        lastSentR2ZoneTarget = targetZone

        queueSfx(UInt8(DS_EVT_SAFE_PIN_LOCK), intensity: 0.78, pan: 0.0)
        queueRumble(left: 85, right: 115, durationMs: 55)
        queueLightbar((30, 210, 255), force: true)
    }

    private func stepDetentProbing(dt: Double, input: DsInputState, risingBtns: UInt32) {
        if stage2GraceTimer > 0 {
            stage2GraceTimer = max(0, stage2GraceTimer - dt)
        }

        currentR2Zone = min(9, max(0, Int((Float(input.r2) / 255.0 * 9.35).rounded())))
        let targetZone = pinDetentZones[currentPinIndex]
        let onDetent = (currentR2Zone == targetZone)

        if currentR2Zone != prevR2Zone {
            prevR2Zone = currentR2Zone
            let intensity: Float = onDetent ? 0.96 : 0.46
            let pan: Float = onDetent ? 0.25 : 0.12
            queueSfx(UInt8(DS_EVT_SAFE_TUMBLER), intensity: intensity, pan: pan)
        }

        if wrongPickTimer > 0 {
            queueLightbar((255, 28, 28))
        } else if onDetent {
            let pulse = 0.65 + 0.35 * sin(simTime * 15.0)
            queueLightbar((UInt8(45 * pulse), UInt8(255 * pulse), UInt8(120 * pulse)))
            statusBanner = "DETENT LOCKED AT ZONE \(currentR2Zone)! PRESS ✕ OR R1 NOW!"
        } else if abs(currentR2Zone - targetZone) == 1 {
            queueLightbar((255, 165, 20))
            statusBanner = "STAGE 2 · RESISTANCE BUILDING NEARBY (ZONE \(currentR2Zone))"
        } else {
            queueLightbar((25, 175, 255))
            statusBanner = "STAGE 2 · SQUEEZE R2 ACROSS ZONES 0–9 TO FEEL MECHANICAL DETENT"
        }

        let confirmPressed = (risingBtns & (UInt32(DS_BTN_CROSS) | UInt32(DS_BTN_R1))) != 0
        if confirmPressed && stage2GraceTimer <= 0 {
            if onDetent {
                lockCurrentPin()
            } else {
                // Wrong zone misfire penalty
                wrongPickTimer = 0.45
                timeRemaining = max(0, timeRemaining - 3.0)
                statusBanner = "WRONG ZONE! -3.0s PENALTY — FEEL FOR THE HARD R2 BUMP!"
                queueSfx(UInt8(DS_EVT_ABS_PULSE), intensity: 0.9, pan: 0.2)
                queueRumble(left: 140, right: 70, durationMs: 85)
                queueLightbar((255, 25, 25), force: true)
            }
        }
    }

    private func lockCurrentPin() {
        currentPinIndex += 1
        let ledMask: UInt8
        switch currentPinIndex {
        case 1: ledMask = 0x01
        case 2: ledMask = 0x03
        default: ledMask = 0x07
        }
        queuePlayerLeds(ledMask, force: true)

        if currentPinIndex >= 3 {
            // Vault Cracked!
            vaultsCracked += 1
            let timeBonus = Int((timeRemaining * 25.0).rounded())
            score += 1000 * vaultLevel + timeBonus
            stage = .vaultCelebration
            celebrationTimer = 2.4
            shockwaveRadius = 18
            shockwaveAlpha = 1.0
            statusBanner = "VAULT #\(vaultLevel) CRACKED! +\(1000 * vaultLevel + timeBonus) PTS"
            spawnCelebrationParticles()

            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            pendingTriggers = (off, off)
            lastSentR2ZoneTarget = -1
            queueSfx(UInt8(DS_EVT_SAFE_VAULT_OPEN), intensity: 1.0, pan: 0.0)
            queueRumble(left: 200, right: 230, durationMs: 180)
            queueLightbar((255, 205, 30), force: true)
            queuePlayerLeds(0x1F, force: true)
            pendingHudSync = true
        } else {
            // Advance to next pin Stage 1
            stage = .dialing
            dialHoldProgress = 0
            statusBanner = "PIN \(currentPinIndex) LOCKED! SPIN DIAL FOR PIN \(currentPinIndex + 1)/3"
            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            pendingTriggers = (off, off)
            lastSentR2ZoneTarget = -1
            queueSfx(UInt8(DS_EVT_SAFE_PIN_LOCK), intensity: 1.0, pan: 0.0)
            queueRumble(left: 115, right: 155, durationMs: 75)
            queueLightbar((40, 255, 120), force: true)
        }
    }

    private func stepCelebration(dt: Double) {
        celebrationTimer -= dt
        boltRetract = min(1.0, boltRetract + dt * 2.2)

        // All 5 Player LEDs flash during celebration!
        let flashOn = (Int((simTime * 10.0).rounded()) % 2) == 0
        queuePlayerLeds(flashOn ? 0x1F : 0x00)

        let goldPulse = 0.72 + 0.28 * sin(simTime * 12.0)
        queueLightbar((UInt8(255 * goldPulse), UInt8(195 * goldPulse), UInt8(28 * goldPulse)))

        if celebrationTimer <= 0 {
            setupVault(level: vaultLevel + 1, resetDialPosition: false)
        }
    }

    private func stepAlarmBusted(risingBtns: UInt32) {
        let flashOn = (Int((simTime * 6.0).rounded()) % 2) == 0
        queueLightbar(flashOn ? (255, 20, 20) : (60, 0, 0))
        queuePlayerLeds(flashOn ? 0x15 : 0x0A)

        if (risingBtns & UInt32(DS_BTN_CROSS)) != 0 {
            vaultLevel = 1
            vaultsCracked = 0
            score = 0
            setupVault(level: 1, resetDialPosition: true)
        }
    }

    // MARK: - Helpers

    private func makeDetentSpec(targetZone: Int) -> DsTriggerSpec {
        let clamped = max(2, min(8, targetZone))
        var zones: [UInt8] = [0, 1, 1, 1, 1, 1, 1, 1, 2, 2]
        zones[clamped - 1] = 0
        zones[clamped] = 8
        zones[clamped + 1] = 1
        return ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_MULTI_FEEDBACK), zones: zones)
    }

    private func circularDialDist(_ a: Int, _ b: Int) -> Int {
        abs(signedDialDiff(target: a, current: b))
    }

    private func signedDialDiff(target: Int, current: Int) -> Int {
        ((target - current + 150) % 100) - 50
    }

    private func wrapAnglePi(_ angle: Double) -> Double {
        var a = angle
        while a > .pi { a -= 2.0 * .pi }
        while a < -.pi { a += 2.0 * .pi }
        return a
    }

    private func spawnCelebrationParticles() {
        for i in 0..<48 {
            let ang = Double(i) * (2.0 * .pi / 48.0) + Double.random(in: -0.1...0.1)
            let spd = Double.random(in: 120...340)
            particles.append(
                SparkParticle(
                    x: 0,
                    y: 0,
                    vx: cos(ang) * spd,
                    vy: sin(ang) * spd,
                    life: 1.6,
                    maxLife: 1.6,
                    color: i % 3 == 0 ? .white : (i % 2 == 0 ? .amberGlow : .green),
                    size: Double.random(in: 3.0...6.5)
                )
            )
        }
    }

    private func updateParticles(dt: Double) {
        for i in particles.indices.reversed() {
            particles[i].x += particles[i].vx * dt
            particles[i].y += particles[i].vy * dt
            particles[i].vx *= 0.96
            particles[i].vy *= 0.96
            particles[i].life -= dt
            if particles[i].life <= 0 {
                particles.remove(at: i)
            }
        }
    }

    // MARK: - Deferred Effect Queue (No state mutation inside body)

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
            syncHudNow()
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

    private func syncHudNow() {
        if hudLevel != vaultLevel { hudLevel = vaultLevel }
        if hudVaultsCracked != vaultsCracked { hudVaultsCracked = vaultsCracked }
        if hudScore != score { hudScore = score }
    }

    // MARK: - Futuristic Canvas Rendering

    func render(in ctx: inout GraphicsContext, size: CGSize, input: DsInputState) {
        drawBackdropGrid(in: &ctx, size: size)

        let timerHeight: CGFloat = 58
        let sidePanelW: CGFloat = min(330, max(250, size.width * 0.28))
        let dialCenter = CGPoint(x: (size.width - sidePanelW) * 0.5, y: (size.height + timerHeight) * 0.5)
        let dialRadius = min((size.width - sidePanelW) * 0.40, (size.height - timerHeight) * 0.41)

        drawTopHeistBar(in: &ctx, size: size)
        drawVaultDoor(in: &ctx, center: dialCenter, radius: dialRadius)
        drawSideDetentChamber(
            in: &ctx,
            rect: CGRect(x: size.width - sidePanelW - 18, y: 74, width: sidePanelW, height: size.height - 96),
            input: input
        )
        drawCelebrationParticles(in: &ctx, center: dialCenter)

        if isPaused {
            drawOverlayBanner(in: &ctx, size: size, title: "HEIST PAUSED", subtitle: "Press OPTIONS or click Resume to continue", accent: .cyan)
        } else if stage == .alarmBusted {
            drawOverlayBanner(in: &ctx, size: size, title: "SILENT ALARM TRIGGERED", subtitle: "Vault Level \(vaultLevel) timed out — Press ✕ or click New Heist", accent: .red)
        }
    }

    private func drawBackdropGrid(in ctx: inout GraphicsContext, size: CGSize) {
        let step: CGFloat = 42
        var grid = Path()
        var x: CGFloat = 0
        while x < size.width {
            grid.move(to: CGPoint(x: x, y: 0))
            grid.addLine(to: CGPoint(x: x, y: size.height))
            x += step
        }
        var y: CGFloat = 0
        while y < size.height {
            grid.move(to: CGPoint(x: 0, y: y))
            grid.addLine(to: CGPoint(x: size.width, y: y))
            y += step
        }
        ctx.stroke(grid, with: .color(.white.opacity(0.035)), lineWidth: 0.75)
    }

    private func drawTopHeistBar(in ctx: inout GraphicsContext, size: CGSize) {
        // Countdown timer bar + status prompt
        let barRect = CGRect(x: 20, y: 14, width: size.width - 40, height: 42)
        let bg = RoundedRectangle(cornerRadius: 10, style: .continuous).path(in: barRect)
        ctx.fill(bg, with: .color(Color.black.opacity(0.45)))
        ctx.stroke(bg, with: .color(Color.white.opacity(0.1)), lineWidth: 1)

        let timerFrac = max(0.0, min(1.0, timeRemaining / maxVaultTime))
        let timerColor: Color = timeRemaining < 12 ? .red : (timeRemaining < 25 ? .orange : .cyan)

        let meterFrame = CGRect(x: barRect.minX + 14, y: barRect.maxY - 12, width: barRect.width - 28, height: 6)
        ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: meterFrame), with: .color(.white.opacity(0.08)))
        let fillFrame = CGRect(x: meterFrame.minX, y: meterFrame.minY, width: meterFrame.width * timerFrac, height: 6)
        ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: fillFrame), with: .color(timerColor))

        let timerText = Text(String(format: "TIME %04.1fs", timeRemaining))
            .font(.system(size: 13, weight: .black, design: .monospaced))
            .foregroundColor(timerColor)
        ctx.draw(ctx.resolve(timerText), at: CGPoint(x: barRect.minX + 16, y: barRect.minY + 14), anchor: .leading)

        let bannerText = Text(statusBanner)
            .font(.system(size: 11, weight: .bold, design: .monospaced))
            .foregroundColor(stage == .vaultCelebration ? .amberGlow : .white.opacity(0.9))
        ctx.draw(ctx.resolve(bannerText), at: CGPoint(x: barRect.midX + 35, y: barRect.minY + 14), anchor: .center)
    }

    private func drawVaultDoor(in ctx: inout GraphicsContext, center: CGPoint, radius: CGFloat) {
        let shakeX: CGFloat = wrongPickTimer > 0 ? CGFloat(sin(simTime * 55.0) * 6.0 * wrongPickTimer) : 0
        let c = CGPoint(x: center.x + shakeX, y: center.y)

        // Shockwave ring on unlock
        if shockwaveAlpha > 0 {
            let swR = radius * 0.5 + shockwaveRadius
            let swRect = CGRect(x: c.x - swR, y: c.y - swR, width: swR * 2, height: swR * 2)
            ctx.stroke(Path(ellipseIn: swRect), with: .color(.amberGlow.opacity(shockwaveAlpha)), lineWidth: 5)
        }

        // Outer armored bezel
        let outerR = radius * 1.12
        let outerRect = CGRect(x: c.x - outerR, y: c.y - outerR, width: outerR * 2, height: outerR * 2)
        ctx.fill(
            Path(ellipseIn: outerRect),
            with: .radialGradient(
                Gradient(colors: [Color(red: 0.14, green: 0.17, blue: 0.23), Color(red: 0.05, green: 0.06, blue: 0.10)]),
                center: c,
                startRadius: radius * 0.2,
                endRadius: outerR
            )
        )
        ctx.stroke(Path(ellipseIn: outerRect), with: .color(.white.opacity(0.18)), lineWidth: 2)

        // 4 heavy locking bolts (retract outward during vault celebration)
        let retractPx = CGFloat(boltRetract) * radius * 0.24
        for b in 0..<4 {
            let ang = Double(b) * (.pi / 2.0) + (.pi / 4.0)
            let bx = c.x + cos(ang) * (outerR * 0.89 - retractPx)
            let by = c.y + sin(ang) * (outerR * 0.89 - retractPx)
            var bolt = Path()
            bolt.addRoundedRect(in: CGRect(x: -14, y: -7, width: 28, height: 14), cornerSize: CGSize(width: 4, height: 4))
            let xform = CGAffineTransform(translationX: bx, y: by).rotated(by: ang)
            let transformed = bolt.applying(xform)
            let boltColor: Color = stage == .vaultCelebration ? .green : .white.opacity(0.45)
            ctx.fill(transformed, with: .color(boltColor))
            ctx.stroke(transformed, with: .color(.white.opacity(0.6)), lineWidth: 1)
        }

        // Proximity heat halo for Stage 1
        let target = pinDialTargets[min(2, currentPinIndex)]
        let absDist = circularDialDist(target, dialTick)
        let ringColor: Color
        if stage == .vaultCelebration {
            ringColor = .amberGlow
        } else if stage == .detentProbing {
            ringColor = currentR2Zone == pinDetentZones[min(2, currentPinIndex)] ? .green : .cyan
        } else if absDist <= 1 {
            ringColor = .green
        } else if absDist <= 4 {
            ringColor = .amberGlow
        } else {
            ringColor = .cyan
        }

        let haloRect = CGRect(x: c.x - radius, y: c.y - radius, width: radius * 2, height: radius * 2)
        ctx.stroke(Path(ellipseIn: haloRect), with: .color(ringColor.opacity(0.28)), lineWidth: 16)
        ctx.stroke(Path(ellipseIn: haloRect), with: .color(ringColor.opacity(0.85)), lineWidth: 2.5)

        // 100 Machined Dial Ticks (0..99) rotating smoothly with dialContinuous
        let dialAngleRad = -(dialContinuous / 100.0) * 2.0 * .pi
        for tick in 0..<100 {
            let theta = Double(tick) / 100.0 * 2.0 * .pi + dialAngleRad - (.pi / 2.0)
            let isMajor = (tick % 10 == 0)
            let isMid = (tick % 5 == 0)
            let rOut = radius * 0.96
            let rIn = radius * (isMajor ? 0.82 : (isMid ? 0.87 : 0.91))

            var p = Path()
            p.move(to: CGPoint(x: c.x + cos(theta) * rIn, y: c.y + sin(theta) * rIn))
            p.addLine(to: CGPoint(x: c.x + cos(theta) * rOut, y: c.y + sin(theta) * rOut))
            ctx.stroke(
                p,
                with: .color(isMajor ? .white.opacity(0.92) : .white.opacity(0.32)),
                lineWidth: isMajor ? 2.2 : 1.0
            )

            if isMajor {
                let lblR = radius * 0.72
                let txt = Text(String(format: "%02d", tick))
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                    .foregroundColor(.white.opacity(0.82))
                ctx.draw(
                    ctx.resolve(txt),
                    at: CGPoint(x: c.x + cos(theta) * lblR, y: c.y + sin(theta) * lblR),
                    anchor: .center
                )
            }
        }

        // Fixed top index needle
        var needle = Path()
        needle.move(to: CGPoint(x: c.x, y: c.y - radius * 1.05))
        needle.addLine(to: CGPoint(x: c.x - 8, y: c.y - radius * 1.19))
        needle.addLine(to: CGPoint(x: c.x + 8, y: c.y - radius * 1.19))
        needle.closeSubpath()
        ctx.fill(needle, with: .color(ringColor))

        // Inner machined knob + Touchpad contact indicator
        let innerR = radius * 0.52
        let innerRect = CGRect(x: c.x - innerR, y: c.y - innerR, width: innerR * 2, height: innerR * 2)
        ctx.fill(
            Path(ellipseIn: innerRect),
            with: .radialGradient(
                Gradient(colors: [Color(red: 0.18, green: 0.21, blue: 0.29), Color(red: 0.08, green: 0.10, blue: 0.15)]),
                center: CGPoint(x: c.x - innerR * 0.25, y: c.y - innerR * 0.25),
                startRadius: 4,
                endRadius: innerR
            )
        )
        ctx.stroke(Path(ellipseIn: innerRect), with: .color(.white.opacity(0.25)), lineWidth: 1.5)

        // Stage 1 hold-on-target 0.4s lock-on progress ring
        if stage == .dialing && dialHoldProgress > 0 {
            let frac = min(1.0, dialHoldProgress / 0.4)
            var arc = Path()
            arc.addArc(
                center: c,
                radius: innerR * 0.88,
                startAngle: .degrees(-90),
                endAngle: .degrees(-90 + 360 * frac),
                clockwise: false
            )
            ctx.stroke(arc, with: .color(.green), style: StrokeStyle(lineWidth: 6, lineCap: .round))
        }

        // Live touchpad finger dot mapped onto inner dial knob
        if let touch = activeTouchNorm {
            let tx = c.x + (touch.x - 0.5) * innerR * 1.35
            let ty = c.y + (touch.y - 0.5) * innerR * 0.9
            let dotR: CGFloat = 7
            let dotRect = CGRect(x: tx - dotR, y: ty - dotR, width: dotR * 2, height: dotR * 2)
            ctx.fill(Path(ellipseIn: dotRect), with: .color(.cyan))
            ctx.stroke(Path(ellipseIn: dotRect), with: .color(.white), lineWidth: 1.5)
        }

        // Center digital readout
        let stageBadge = Text(stage == .dialing ? "STAGE 1 · DIAL" : (stage == .detentProbing ? "STAGE 2 · R2 DETENT" : (stage == .vaultCelebration ? "UNLOCKED!" : "ALARM!")))
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(ringColor)
        ctx.draw(ctx.resolve(stageBadge), at: CGPoint(x: c.x, y: c.y - 26), anchor: .center)

        let dialStr = stage == .detentProbing
            ? "Z\(currentR2Zone)"
            : String(format: "%02d", dialTick)
        let bigNum = Text(dialStr)
            .font(.system(size: 42, weight: .black, design: .monospaced))
            .foregroundColor(.white)
        ctx.draw(ctx.resolve(bigNum), at: CGPoint(x: c.x, y: c.y + 4), anchor: .center)

        let proxHint: String
        if stage == .dialing {
            if absDist <= 1 {
                proxHint = "HOLD STEADY!"
            } else if absDist <= 4 {
                proxHint = "HOT (±4)"
            } else if absDist <= 12 {
                proxHint = "WARMING"
            } else {
                proxHint = "SEARCHING"
            }
        } else if stage == .detentProbing {
            proxHint = currentR2Zone == pinDetentZones[min(2, currentPinIndex)] ? "PRESS ✕ / R1" : "FEEL BUMP"
        } else {
            proxHint = "VAULT OPEN"
        }
        let subTxt = Text(proxHint)
            .font(.system(size: 11, weight: .bold, design: .monospaced))
            .foregroundColor(ringColor)
        ctx.draw(ctx.resolve(subTxt), at: CGPoint(x: c.x, y: c.y + 34), anchor: .center)
    }

    private func drawSideDetentChamber(in ctx: inout GraphicsContext, rect: CGRect, input: DsInputState) {
        let panelPath = RoundedRectangle(cornerRadius: 14, style: .continuous).path(in: rect)
        ctx.fill(panelPath, with: .color(Color.black.opacity(0.45)))
        ctx.stroke(panelPath, with: .color(.white.opacity(0.12)), lineWidth: 1)

        // 1) 3 Lock Pins + 5 Player LEDs mirror
        let header = Text("TUMBLER PINS & PLAYER LEDS")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.secondary)
        ctx.draw(ctx.resolve(header), at: CGPoint(x: rect.minX + 16, y: rect.minY + 20), anchor: .leading)

        let pinW = (rect.width - 48) / 3.0
        for idx in 0..<3 {
            let locked = idx < currentPinIndex || stage == .vaultCelebration
            let active = idx == currentPinIndex && stage != .vaultCelebration
            let px = rect.minX + 16 + CGFloat(idx) * (pinW + 8)
            let pr = CGRect(x: px, y: rect.minY + 34, width: pinW, height: 64)
            let pPath = RoundedRectangle(cornerRadius: 9, style: .continuous).path(in: pr)
            let col: Color = locked ? .green : (active ? .amberGlow : .white.opacity(0.25))
            ctx.fill(pPath, with: .color(locked ? Color.green.opacity(0.18) : (active ? Color.amberGlow.opacity(0.15) : Color.white.opacity(0.04))))
            ctx.stroke(pPath, with: .color(col.opacity(0.8)), lineWidth: active || locked ? 1.5 : 1)

            let pTitle = Text("PIN \(idx + 1)")
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .foregroundColor(.white)
            ctx.draw(ctx.resolve(pTitle), at: CGPoint(x: pr.midX, y: pr.minY + 18), anchor: .center)

            let pState = locked ? "LOCKED" : (active ? (stage == .dialing ? "DIAL" : "R2 DETENT") : "WAIT")
            let pSub = Text(pState)
                .font(.system(size: 10, weight: .black, design: .monospaced))
                .foregroundColor(col)
            ctx.draw(ctx.resolve(pSub), at: CGPoint(x: pr.midX, y: pr.minY + 42), anchor: .center)
        }

        // 5 Player LEDs bar
        let ledY = rect.minY + 114
        let ledSpacing: CGFloat = 24
        let startLedX = rect.midX - 2.0 * ledSpacing
        let activeMask: UInt8
        if stage == .vaultCelebration {
            activeMask = (Int((simTime * 10.0).rounded()) % 2) == 0 ? 0x1F : 0x00
        } else {
            activeMask = currentPinIndex == 0 ? 0x00 : (currentPinIndex == 1 ? 0x01 : (currentPinIndex == 2 ? 0x03 : 0x07))
        }
        for led in 0..<5 {
            let on = (activeMask & (1 << led)) != 0
            let lr = CGRect(x: startLedX + CGFloat(led) * ledSpacing - 8, y: ledY, width: 16, height: 6)
            ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: lr), with: .color(on ? .white : .white.opacity(0.14)))
        }

        // 2) 10-Zone R2 Mechanical Detent Meter
        let secTitle = Text("R2 10-ZONE MECHANICAL DETENT")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.cyan)
        ctx.draw(ctx.resolve(secTitle), at: CGPoint(x: rect.minX + 16, y: rect.minY + 142), anchor: .leading)

        let activeZone = currentR2Zone
        let targetZone = pinDetentZones[min(2, currentPinIndex)]
        let zoneTop = rect.minY + 160
        let zoneAreaH = max(140, rect.maxY - zoneTop - 62)
        let rowH = zoneAreaH / 10.0

        for z in 0..<10 {
            let rowRect = CGRect(x: rect.minX + 16, y: zoneTop + CGFloat(z) * rowH + 2, width: rect.width - 32, height: rowH - 4)
            let isCur = (z == activeZone) && stage == .detentProbing
            let isDetentMatch = isCur && (z == targetZone)

            let fillCol: Color
            if isDetentMatch {
                fillCol = .green.opacity(0.85)
            } else if isCur {
                fillCol = .cyan.opacity(0.65)
            } else {
                fillCol = .white.opacity(0.06)
            }
            let rPath = RoundedRectangle(cornerRadius: 5).path(in: rowRect)
            ctx.fill(rPath, with: .color(fillCol))
            if isCur {
                ctx.stroke(rPath, with: .color(.white), lineWidth: 1.5)
            }

            let zLbl = Text("ZONE \(z)")
                .font(.system(size: 10, weight: .bold, design: .monospaced))
                .foregroundColor(isCur ? .black : .white.opacity(0.7))
            ctx.draw(ctx.resolve(zLbl), at: CGPoint(x: rowRect.minX + 10, y: rowRect.midY), anchor: .leading)

            if isDetentMatch {
                let badge = Text("NOTCH! PRESS ✕ / R1")
                    .font(.system(size: 9, weight: .black, design: .monospaced))
                    .foregroundColor(.black)
                ctx.draw(ctx.resolve(badge), at: CGPoint(x: rowRect.maxX - 10, y: rowRect.midY), anchor: .trailing)
            } else if isCur {
                let hwTxt = Text(input.r2_force_status == 1 ? "RESIST" : "PROBE")
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .foregroundColor(.black)
                ctx.draw(ctx.resolve(hwTxt), at: CGPoint(x: rowRect.maxX - 10, y: rowRect.midY), anchor: .trailing)
            }
        }

        // Bottom live R2 trigger pull bar
        let r2Frac = CGFloat(input.r2) / 255.0
        let footRect = CGRect(x: rect.minX + 16, y: rect.maxY - 42, width: rect.width - 32, height: 10)
        ctx.fill(RoundedRectangle(cornerRadius: 5).path(in: footRect), with: .color(.white.opacity(0.08)))
        let pullRect = CGRect(x: footRect.minX, y: footRect.minY, width: footRect.width * r2Frac, height: 10)
        ctx.fill(RoundedRectangle(cornerRadius: 5).path(in: pullRect), with: .color(.amberGlow))

        let footLbl = Text("R2 PULL: \(input.r2)/255  •  HW FORCE: \(input.r2_force_status == 1 ? "RESISTING" : "FREE")")
            .font(.system(size: 9, weight: .bold, design: .monospaced))
            .foregroundColor(.secondary)
        ctx.draw(ctx.resolve(footLbl), at: CGPoint(x: rect.midX, y: rect.maxY - 18), anchor: .center)
    }

    private func drawCelebrationParticles(in ctx: inout GraphicsContext, center: CGPoint) {
        for p in particles {
            let alpha = max(0, p.life / p.maxLife)
            let r = CGRect(x: center.x + p.x - p.size * 0.5, y: center.y + p.y - p.size * 0.5, width: p.size, height: p.size)
            ctx.fill(Path(ellipseIn: r), with: .color(p.color.opacity(alpha)))
        }
    }

    private func drawOverlayBanner(in ctx: inout GraphicsContext, size: CGSize, title: String, subtitle: String, accent: Color) {
        let bgRect = CGRect(x: 0, y: 0, width: size.width, height: size.height)
        ctx.fill(Path(bgRect), with: .color(Color.black.opacity(0.62)))

        let card = CGRect(x: size.width * 0.5 - 240, y: size.height * 0.5 - 64, width: 480, height: 128)
        let cardPath = RoundedRectangle(cornerRadius: 16, style: .continuous).path(in: card)
        ctx.fill(cardPath, with: .color(Color(red: 0.06, green: 0.08, blue: 0.14)))
        ctx.stroke(cardPath, with: .color(accent), lineWidth: 2)

        let t = Text(title)
            .font(.system(size: 24, weight: .black, design: .rounded))
            .foregroundColor(accent)
        ctx.draw(ctx.resolve(t), at: CGPoint(x: card.midX, y: card.midY - 16), anchor: .center)

        let s = Text(subtitle)
            .font(.system(size: 12, weight: .semibold, design: .monospaced))
            .foregroundColor(.white.opacity(0.88))
        ctx.draw(ctx.resolve(s), at: CGPoint(x: card.midX, y: card.midY + 22), anchor: .center)
    }
}
