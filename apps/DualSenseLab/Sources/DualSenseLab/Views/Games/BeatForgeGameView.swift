import SwiftUI
import CDualSenseCore

/// Beat Forge Rhythm: 120 BPM Synthwave Game with Face Buttons, Touchpad Swipes, L2/R2 Bass Drops & 5-LED Multiplier.
public struct BeatForgeGameView: View {
    @EnvironmentObject var store: ControllerStore
    @StateObject private var engine = BeatForgeEngine()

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
                            Color(red: 0.04, green: 0.02, blue: 0.09),
                            Color(red: 0.07, green: 0.03, blue: 0.14)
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
        HStack(spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "music.quarternote.3")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundColor(.pink)
                VStack(alignment: .leading, spacing: 1) {
                    Text("BEAT FORGE RHYTHM")
                        .font(.system(size: 13, weight: .black, design: .rounded))
                    Text("□ ✕ ○ △ Lanes  •  Golden Touchpad Scratch  •  L2/R2 Trigger Bass Drops")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundColor(.secondary)
                }
            }

            Spacer()

            Picker("BPM", selection: $engine.bpm) {
                Text("100 BPM").tag(100)
                Text("120 BPM").tag(120)
                Text("140 BPM").tag(140)
            }
            .pickerStyle(.segmented)
            .frame(width: 225)
            .controlSize(.small)

            HStack(spacing: 10) {
                statPill(label: "SCORE", value: "\(engine.hudScore)", color: .cyan)
                statPill(label: "MAX COMBO", value: "\(engine.hudMaxCombo)", color: .yellow)
                statPill(label: "ACCURACY", value: String(format: "%.1f%%", engine.hudAccuracy), color: .green)
            }

            Button {
                engine.togglePlayPause(store: store)
            } label: {
                Label(
                    engine.isPlaying ? "Pause" : (engine.hasStarted ? "Resume" : "Start"),
                    systemImage: engine.isPlaying ? "pause.fill" : "play.fill"
                )
                .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(engine.isPlaying ? .orange : .pink)
            .controlSize(.small)

            Button {
                engine.restartSong(store: store)
            } label: {
                Label("Restart", systemImage: "arrow.counterclockwise")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color(red: 0.055, green: 0.035, blue: 0.105))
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

// MARK: - Beat Forge Engine (@MainActor, 60-120 FPS)

@MainActor
private final class BeatForgeEngine: ObservableObject {

    enum NoteKind {
        case square
        case cross
        case circle
        case triangle
        case touchSwipe
        case l2BassDrop
        case r2BassDrop

        var laneIndex: Int {
            switch self {
            case .square: return 0
            case .cross: return 1
            case .circle: return 2
            case .triangle: return 3
            default: return -1
            }
        }

        var color: Color {
            switch self {
            case .square: return Color(red: 1.0, green: 0.25, blue: 0.72)
            case .cross: return Color(red: 0.22, green: 0.68, blue: 1.0)
            case .circle: return Color(red: 1.0, green: 0.28, blue: 0.36)
            case .triangle: return Color(red: 0.20, green: 0.96, blue: 0.58)
            case .touchSwipe: return Color(red: 1.0, green: 0.84, blue: 0.16)
            case .l2BassDrop: return .cyan
            case .r2BassDrop: return .orange
            }
        }

        var symbol: String {
            switch self {
            case .square: return "□"
            case .cross: return "✕"
            case .circle: return "○"
            case .triangle: return "△"
            case .touchSwipe: return "◀ TOUCHPAD SCRATCH ▶"
            case .l2BassDrop: return "L2 BASS DROP"
            case .r2BassDrop: return "R2 BASS DROP"
            }
        }

        var pan: Float {
            switch self {
            case .square: return -0.75
            case .cross: return -0.25
            case .circle: return 0.25
            case .triangle: return 0.75
            case .touchSwipe: return 0.0
            case .l2BassDrop: return -0.55
            case .r2BassDrop: return 0.55
            }
        }
    }

    struct ChartNote: Identifiable {
        let id: Int
        let targetBeat: Double
        let kind: NoteKind
        var judged: Bool = false
    }

    struct HitBurst {
        var x: CGFloat
        var y: CGFloat
        var radius: CGFloat
        var alpha: Double
        var color: Color
    }

    struct JudgeCallout {
        var text: String
        var x: CGFloat
        var y: CGFloat
        var alpha: Double
        var color: Color
    }

    struct Spark {
        var x: CGFloat
        var y: CGFloat
        var vx: CGFloat
        var vy: CGFloat
        var life: Double
        var maxLife: Double
        var color: Color
    }

    @Published var bpm: Int = 120
    @Published var isPlaying: Bool = false
    @Published var hasStarted: Bool = false
    @Published var hudScore: Int = 0
    @Published var hudMaxCombo: Int = 0
    @Published var hudAccuracy: Double = 100.0

    private var isActive: Bool = false
    private var lastTimestamp: TimeInterval = 0
    private var simTime: Double = 0

    // Musical clock
    private var currentBeat: Double = 0.0
    private var lastEighthStep: Int = -1
    private var lastQuarterBeat: Int = -1
    private var beatPulse: Double = 0.0
    private var generatedUpToBar: Int = 0
    private var nextNoteId: Int = 1
    private var notes: [ChartNote] = []

    // Scoring & Streak
    private var score: Int = 0
    private var combo: Int = 0
    private var maxCombo: Int = 0
    private var perfectCount: Int = 0
    private var greatCount: Int = 0
    private var missCount: Int = 0
    private var streakMultiplier: Int = 1

    // Visual FX
    private var laneFlash: [Double] = [0, 0, 0, 0]
    private var swipeBarFlash: Double = 0
    private var l2DropFlash: Double = 0
    private var r2DropFlash: Double = 0
    private var bursts: [HitBurst] = []
    private var callouts: [JudgeCallout] = []
    private var sparks: [Spark] = []

    // Input edge / gesture tracking
    private var prevButtons: UInt32 = 0
    private var l2Engaged: Bool = false
    private var r2Engaged: Bool = false
    private var prevTouchActive: Bool = false
    private var prevTouchId: UInt8 = 0
    private var prevTouchX: Double = 0
    private var prevTouchY: Double = 0
    private var swipeCooldown: Double = 0
    private var swipeTravelAccum: Double = 0
    private var swipeTravelWindow: Double = 0

    // Dynamic L2/R2 Bass Drop trigger arming
    private var l2BassVibActive: Bool = false
    private var r2BassVibActive: Bool = false

    // Deferred effect queue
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

    private let scrollBeatsVisible: Double = 4.2

    func activate(store: ControllerStore) {
        isActive = true
        lastTimestamp = 0
        restartSong(store: store, autoStart: false)
    }

    func deactivate() {
        isActive = false
        pendingTriggers = nil
        pendingLightbar = nil
        pendingPlayerLeds = nil
        pendingSfx.removeAll()
        pendingRumble = nil
    }

    func togglePlayPause(store: ControllerStore) {
        if !hasStarted {
            hasStarted = true
            isPlaying = true
        } else {
            isPlaying.toggle()
        }
        if !isPlaying {
            l2BassVibActive = false
            r2BassVibActive = false
            let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            store.setGameTriggers(l2: off, r2: off)
        }
    }

    func restartSong(store: ControllerStore, autoStart: Bool = true) {
        currentBeat = -1.5 // 1.5-beat lead-in before beat 0
        lastEighthStep = -10
        lastQuarterBeat = -10
        beatPulse = 0
        generatedUpToBar = 0
        nextNoteId = 1
        notes.removeAll()
        bursts.removeAll()
        callouts.removeAll()
        sparks.removeAll()
        laneFlash = [0, 0, 0, 0]
        swipeBarFlash = 0
        l2DropFlash = 0
        r2DropFlash = 0

        score = 0
        combo = 0
        maxCombo = 0
        perfectCount = 0
        greatCount = 0
        missCount = 0
        streakMultiplier = 1

        l2BassVibActive = false
        r2BassVibActive = false
        isPlaying = autoStart
        hasStarted = autoStart

        generateBars(throughBar: 4)

        let off = ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        pendingTriggers = (off, off)
        queuePlayerLeds(0x01, force: true)
        queueLightbar((30, 80, 220), force: true)
        pendingHudSync = true
        flushPendingEffects(to: store)
    }

    // MARK: - Tick (60-120 FPS)

    func tick(now: TimeInterval, input: DsInputState, imu: DsImuOutput, store: ControllerStore) {
        _ = imu
        guard isActive else { return }

        let rawDt = lastTimestamp == 0 ? (1.0 / 60.0) : max(0.0, now - lastTimestamp)
        if lastTimestamp != 0 && rawDt < 0.0005 {
            return
        }
        lastTimestamp = now
        let dt = min(0.033, rawDt)
        simTime += dt

        let risingBtns = input.buttons & ~prevButtons
        prevButtons = input.buttons

        // OPTIONS toggles start/pause; CROSS starts if never started
        if (risingBtns & UInt32(DS_BTN_OPTIONS)) != 0 || (!hasStarted && (risingBtns & UInt32(DS_BTN_CROSS)) != 0) {
            Task { @MainActor [weak self, weak store] in
                guard let self, let store, self.isActive else { return }
                self.togglePlayPause(store: store)
            }
            return
        }

        // Decay visual FX
        for i in 0..<4 { laneFlash[i] = max(0, laneFlash[i] - dt * 5.0) }
        swipeBarFlash = max(0, swipeBarFlash - dt * 4.5)
        l2DropFlash = max(0, l2DropFlash - dt * 4.5)
        r2DropFlash = max(0, r2DropFlash - dt * 4.5)
        beatPulse = max(0, beatPulse - dt * 3.8)
        if swipeCooldown > 0 { swipeCooldown = max(0, swipeCooldown - dt) }

        updateEffects(dt: dt)

        guard isPlaying else { return }

        let beatsPerSec = Double(bpm) / 60.0
        let secPerBeat = 1.0 / beatsPerSec
        currentBeat += dt * beatsPerSec

        // Ensure upcoming chart bars exist
        let curBar = max(0, Int(floor(currentBeat / 4.0)))
        if generatedUpToBar < curBar + 4 {
            generateBars(throughBar: curBar + 4)
        }

        // Procedural Synth Beat Loop (8th-note grid)
        if currentBeat >= 0 {
            let eighth = Int(floor(currentBeat * 2.0))
            if eighth > lastEighthStep {
                lastEighthStep = eighth
                triggerBeatStep(eighthStep: eighth)
            }

            let quarter = Int(floor(currentBeat))
            if quarter > lastQuarterBeat {
                lastQuarterBeat = quarter
                beatPulse = 1.0
            }
        }

        // Dynamic L2/R2 Bass Drop Vibration Arming as bass drops approach
        updateBassDropTriggerArming()

        // Evaluate Face Buttons, Touchpad Scratch, and L2/R2 Triggers
        evaluatePlayerInputs(dt: dt, secPerBeat: secPerBeat, input: input, risingBtns: risingBtns)

        // Check missed notes past judgment window
        evaluateMissedNotes(secPerBeat: secPerBeat)

        // Prune old judged notes far behind hit line
        notes.removeAll { $0.judged && (currentBeat - $0.targetBeat) > 2.5 }

        // Beat-Synced RGB Lightbar
        updateBeatSyncedLightbar()

        if hasPendingWork {
            scheduleEffectsFlush(store: store)
        }
    }

    private func triggerBeatStep(eighthStep: Int) {
        let step = ((eighthStep % 8) + 8) % 8
        switch step {
        case 0:
            queueSfx(UInt8(DS_EVT_ABS_PULSE), intensity: 0.58, pan: 0.0)
        case 4:
            queueSfx(UInt8(DS_EVT_ABS_PULSE), intensity: 0.50, pan: 0.0)
        case 2, 6:
            queueSfx(UInt8(DS_EVT_GEAR_SHIFT), intensity: 0.36, pan: 0.12)
        default:
            let hatPan: Float = (step == 1 || step == 5) ? -0.35 : 0.35
            queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.24, pan: hatPan)
        }
    }

    private func updateBassDropTriggerArming() {
        var wantL2 = false
        var wantR2 = false
        for n in notes where !n.judged {
            let delta = n.targetBeat - currentBeat
            if delta >= -0.15 && delta <= 1.35 {
                if n.kind == .l2BassDrop { wantL2 = true }
                if n.kind == .r2BassDrop { wantR2 = true }
            }
        }
        if wantL2 != l2BassVibActive || wantR2 != r2BassVibActive {
            l2BassVibActive = wantL2
            r2BassVibActive = wantR2
            let l2Spec = wantL2
                ? ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 1, p1: 7, p2: 28)
                : ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            let r2Spec = wantR2
                ? ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 1, p1: 7, p2: 28)
                : ControllerStore.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            pendingTriggers = (l2Spec, r2Spec)
        }
    }

    private func evaluatePlayerInputs(dt: Double, secPerBeat: Double, input: DsInputState, risingBtns: UInt32) {
        // 1) Face Buttons
        if (risingBtns & UInt32(DS_BTN_SQUARE)) != 0 {
            laneFlash[0] = 1.0
            judgeInput(kind: .square, secPerBeat: secPerBeat, swipePan: nil)
        }
        if (risingBtns & UInt32(DS_BTN_CROSS)) != 0 {
            laneFlash[1] = 1.0
            judgeInput(kind: .cross, secPerBeat: secPerBeat, swipePan: nil)
        }
        if (risingBtns & UInt32(DS_BTN_CIRCLE)) != 0 {
            laneFlash[2] = 1.0
            judgeInput(kind: .circle, secPerBeat: secPerBeat, swipePan: nil)
        }
        if (risingBtns & UInt32(DS_BTN_TRIANGLE)) != 0 {
            laneFlash[3] = 1.0
            judgeInput(kind: .triangle, secPerBeat: secPerBeat, swipePan: nil)
        }

        // 2) Touchpad Swipe / Scratch (or Touchpad click backup)
        var touchSwipeTriggered = false
        var swipeDirPan: Float = 0.0
        let t0 = input.touch.0
        if t0.active {
            let tx = Double(t0.x)
            let ty = Double(t0.y)
            if prevTouchActive && prevTouchId == t0.tracking_id {
                let dx = tx - prevTouchX
                let dy = ty - prevTouchY
                let dist = hypot(dx, dy)
                let speed = dist / max(0.001, dt)
                if speed > 850.0 {
                    swipeTravelAccum += dist
                    swipeTravelWindow += dt
                } else {
                    swipeTravelAccum *= 0.7
                    swipeTravelWindow = 0
                }
                if swipeCooldown <= 0 && (speed > 1350.0 || (swipeTravelAccum > 135.0 && swipeTravelWindow <= 0.16)) {
                    touchSwipeTriggered = true
                    swipeDirPan = dx >= 0 ? 0.55 : -0.55
                    swipeCooldown = 0.17
                    swipeTravelAccum = 0
                    swipeTravelWindow = 0
                }
            } else {
                swipeTravelAccum = 0
                swipeTravelWindow = 0
            }
            prevTouchActive = true
            prevTouchId = t0.tracking_id
            prevTouchX = tx
            prevTouchY = ty
        } else {
            prevTouchActive = false
            swipeTravelAccum = 0
            swipeTravelWindow = 0
        }

        if (risingBtns & UInt32(DS_BTN_TOUCHPAD)) != 0 && swipeCooldown <= 0 {
            touchSwipeTriggered = true
            swipeDirPan = 0.0
            swipeCooldown = 0.16
        }

        if touchSwipeTriggered {
            swipeBarFlash = 1.0
            judgeInput(kind: .touchSwipe, secPerBeat: secPerBeat, swipePan: swipeDirPan)
        }

        // 3) L2 / R2 Bass Drop Pulls (Schmitt trigger + digital fallback)
        if !l2Engaged && (input.l2 >= 130 || (risingBtns & UInt32(DS_BTN_L2_DIGITAL)) != 0) {
            l2Engaged = true
            l2DropFlash = 1.0
            judgeInput(kind: .l2BassDrop, secPerBeat: secPerBeat, swipePan: nil)
        } else if l2Engaged && input.l2 < 95 && (input.buttons & UInt32(DS_BTN_L2_DIGITAL)) == 0 {
            l2Engaged = false
        }

        if !r2Engaged && (input.r2 >= 130 || (risingBtns & UInt32(DS_BTN_R2_DIGITAL)) != 0) {
            r2Engaged = true
            r2DropFlash = 1.0
            judgeInput(kind: .r2BassDrop, secPerBeat: secPerBeat, swipePan: nil)
        } else if r2Engaged && input.r2 < 95 && (input.buttons & UInt32(DS_BTN_R2_DIGITAL)) == 0 {
            r2Engaged = false
        }
    }

    private func judgeInput(kind: NoteKind, secPerBeat: Double, swipePan: Float?) {
        let maxWindowSec = 0.165
        var bestIndex: Int? = nil
        var bestErr = Double.greatestFiniteMagnitude

        for i in notes.indices where !notes[i].judged && notes[i].kind == kind {
            let err = abs(notes[i].targetBeat - currentBeat) * secPerBeat
            if err <= maxWindowSec && err < bestErr {
                bestErr = err
                bestIndex = i
            }
        }

        guard let hitIdx = bestIndex else {
            // Soft dry feedback when tapping off-note
            queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: 0.35, pan: kind.pan)
            return
        }

        notes[hitIdx].judged = true
        let isPerfect = bestErr <= 0.072
        let basePts = isPerfect ? 300 : 150

        combo += 1
        if combo > maxCombo { maxCombo = combo }
        if isPerfect {
            perfectCount += 1
        } else {
            greatCount += 1
        }

        updateStreakMultiplier()
        score += basePts * streakMultiplier
        pendingHudSync = true

        // Hit Audio + Haptics
        switch kind {
        case .square, .cross, .circle, .triangle:
            queueSfx(UInt8(DS_EVT_TOUCHPAD_CLICK), intensity: isPerfect ? 0.95 : 0.78, pan: kind.pan)
            if isPerfect {
                queueSfx(UInt8(DS_EVT_GEAR_SHIFT), intensity: 0.55, pan: kind.pan)
            }
        case .touchSwipe:
            queueSfx(UInt8(DS_EVT_BOW_RELEASE), intensity: 1.0, pan: swipePan ?? 0.0)
            queueRumble(left: 75, right: 75, durationMs: 45)
        case .l2BassDrop:
            queueSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 1.0, pan: -0.55)
            queueRumble(left: 175, right: 110, durationMs: 65)
        case .r2BassDrop:
            queueSfx(UInt8(DS_EVT_IMPACT_BOOM), intensity: 1.0, pan: 0.55)
            queueRumble(left: 110, right: 175, durationMs: 65)
        }

        let label = isPerfect
            ? "PERFECT +\(basePts)\(streakMultiplier > 1 ? " ×\(streakMultiplier)" : "")"
            : "GREAT +\(basePts)\(streakMultiplier > 1 ? " ×\(streakMultiplier)" : "")"
        spawnHitVisual(kind: kind, label: label, color: isPerfect ? .yellow : kind.color)
    }

    private func evaluateMissedNotes(secPerBeat: Double) {
        let missCutoffSec = 0.165
        var missedAny = false
        for i in notes.indices where !notes[i].judged {
            let lateSec = (currentBeat - notes[i].targetBeat) * secPerBeat
            if lateSec > missCutoffSec {
                notes[i].judged = true
                missCount += 1
                combo = 0
                missedAny = true
                spawnHitVisual(kind: notes[i].kind, label: "MISS", color: .red, isMiss: true)
            }
        }
        if missedAny {
            updateStreakMultiplier()
            pendingHudSync = true
        }
    }

    private func updateStreakMultiplier() {
        let mult: Int
        if combo >= 30 {
            mult = 5
        } else if combo >= 20 {
            mult = 4
        } else if combo >= 12 {
            mult = 3
        } else if combo >= 5 {
            mult = 2
        } else {
            mult = 1
        }
        streakMultiplier = mult

        // 5 Player LEDs illuminate 1x..5x streak multiplier
        let mask = UInt8((1 << mult) - 1)
        queuePlayerLeds(mask)
    }

    private func updateBeatSyncedLightbar() {
        let barPhase = (max(0, currentBeat) / 8.0).truncatingRemainder(dividingBy: 1.0)
        let baseRGB: (Double, Double, Double)
        if streakMultiplier >= 5 {
            baseRGB = (255, 205, 40) // Hyper Gold
        } else if barPhase < 0.33 {
            baseRGB = (255, 45, 195) // Synthwave Pink
        } else if barPhase < 0.66 {
            baseRGB = (30, 215, 255) // Cyber Cyan
        } else {
            baseRGB = (165, 55, 255) // Ultraviolet
        }
        let env = 0.24 + 0.76 * beatPulse
        let rgb = (
            UInt8(max(0, min(255, baseRGB.0 * env))),
            UInt8(max(0, min(255, baseRGB.1 * env))),
            UInt8(max(0, min(255, baseRGB.2 * env)))
        )
        queueLightbar(rgb)
    }

    // MARK: - Procedural Synthwave Chart Generator

    private func generateBars(throughBar endBar: Int) {
        while generatedUpToBar <= endBar {
            let bar = generatedUpToBar
            let b0 = Double(bar) * 4.0
            let phraseBar = bar % 8

            switch phraseBar {
            case 0:
                addNote(b0 + 0.0, .square)
                addNote(b0 + 1.0, .cross)
                addNote(b0 + 2.0, .circle)
                addNote(b0 + 3.0, .triangle)
            case 1:
                addNote(b0 + 0.0, .cross)
                addNote(b0 + 1.0, .circle)
                addNote(b0 + 1.5, .square)
                addNote(b0 + 2.5, .triangle)
                addNote(b0 + 3.5, .cross)
            case 2:
                addNote(b0 + 0.0, .square)
                addNote(b0 + 1.0, .triangle)
                addNote(b0 + 2.0, .circle)
                addNote(b0 + 3.0, .touchSwipe)
            case 3:
                addNote(b0 + 0.0, .cross)
                addNote(b0 + 1.0, .square)
                addNote(b0 + 2.0, .l2BassDrop)
                addNote(b0 + 3.0, .triangle)
            case 4:
                addNote(b0 + 0.0, .r2BassDrop)
                addNote(b0 + 1.0, .circle)
                addNote(b0 + 2.0, .cross)
                addNote(b0 + 3.0, .touchSwipe)
            case 5:
                addNote(b0 + 0.0, .l2BassDrop)
                addNote(b0 + 1.0, .square)
                addNote(b0 + 1.5, .cross)
                addNote(b0 + 2.5, .r2BassDrop)
                addNote(b0 + 3.5, .triangle)
            case 6:
                addNote(b0 + 0.0, .triangle)
                addNote(b0 + 0.5, .circle)
                addNote(b0 + 1.0, .cross)
                addNote(b0 + 1.5, .square)
                addNote(b0 + 2.5, .touchSwipe)
                addNote(b0 + 3.5, .l2BassDrop)
            default:
                addNote(b0 + 0.0, .r2BassDrop)
                addNote(b0 + 1.0, .cross)
                addNote(b0 + 2.0, .circle)
                addNote(b0 + 3.0, .touchSwipe)
            }

            generatedUpToBar += 1
        }
    }

    private func addNote(_ beat: Double, _ kind: NoteKind) {
        notes.append(ChartNote(id: nextNoteId, targetBeat: beat, kind: kind))
        nextNoteId += 1
    }

    // MARK: - Particles & Visual Popups

    private var lastHighwayRect: CGRect = CGRect(x: 40, y: 20, width: 560, height: 600)

    private func spawnHitVisual(kind: NoteKind, label: String, color: Color, isMiss: Bool = false) {
        let hw = lastHighwayRect
        let hitY = hw.maxY - 64
        let laneW = hw.width / 4.0
        let x: CGFloat
        switch kind {
        case .square, .cross, .circle, .triangle:
            x = hw.minX + (CGFloat(kind.laneIndex) + 0.5) * laneW
        case .touchSwipe:
            x = hw.midX
        case .l2BassDrop:
            x = hw.minX + hw.width * 0.25
        case .r2BassDrop:
            x = hw.minX + hw.width * 0.75
        }

        callouts.append(JudgeCallout(text: label, x: x, y: hitY - 26, alpha: 1.0, color: color))
        if !isMiss {
            bursts.append(HitBurst(x: x, y: hitY, radius: 14, alpha: 0.95, color: color))
            for i in 0..<12 {
                let ang = Double(i) * (2.0 * .pi / 12.0) + Double.random(in: -0.2...0.2)
                let spd = CGFloat.random(in: 90...220)
                sparks.append(
                    Spark(
                        x: x,
                        y: hitY,
                        vx: CGFloat(cos(ang)) * spd,
                        vy: CGFloat(sin(ang)) * spd - 45,
                        life: 0.45,
                        maxLife: 0.45,
                        color: color
                    )
                )
            }
        }
    }

    private func updateEffects(dt: Double) {
        for i in bursts.indices.reversed() {
            bursts[i].radius += CGFloat(dt * 190.0)
            bursts[i].alpha -= dt * 2.8
            if bursts[i].alpha <= 0 { bursts.remove(at: i) }
        }
        for i in callouts.indices.reversed() {
            callouts[i].y -= CGFloat(dt * 52.0)
            callouts[i].alpha -= dt * 1.45
            if callouts[i].alpha <= 0 { callouts.remove(at: i) }
        }
        for i in sparks.indices.reversed() {
            sparks[i].x += sparks[i].vx * CGFloat(dt)
            sparks[i].y += sparks[i].vy * CGFloat(dt)
            sparks[i].life -= dt
            if sparks[i].life <= 0 { sparks.remove(at: i) }
        }
    }

    // MARK: - Deferred Hardware Queue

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
            if hudScore != score { hudScore = score }
            if hudMaxCombo != maxCombo { hudMaxCombo = maxCombo }
            let total = perfectCount + greatCount + missCount
            let acc = total == 0 ? 100.0 : (Double(perfectCount) + 0.6 * Double(greatCount)) / Double(total) * 100.0
            if abs(hudAccuracy - acc) > 0.05 { hudAccuracy = acc }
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

    // MARK: - Synthwave Highway Canvas Rendering

    func render(in ctx: inout GraphicsContext, size: CGSize, input: DsInputState) {
        let sideW: CGFloat = min(310, max(240, size.width * 0.27))
        let hwWidth = min(640, max(360, size.width - sideW - 56))
        let hwRect = CGRect(
            x: max(20, (size.width - sideW - hwWidth) * 0.5),
            y: 16,
            width: hwWidth,
            height: size.height - 32
        )
        lastHighwayRect = hwRect

        drawSynthwaveHorizon(in: &ctx, size: size)
        drawHighway(in: &ctx, rect: hwRect, input: input)
        drawSideScoreboard(
            in: &ctx,
            rect: CGRect(x: size.width - sideW - 16, y: 16, width: sideW, height: size.height - 32),
            input: input
        )

        if !hasStarted {
            drawCenterPrompt(in: &ctx, rect: hwRect, title: "BEAT FORGE", sub: "Press ✕ / OPTIONS or Click Start to Drop the Beat", accent: .pink)
        } else if !isPlaying {
            drawCenterPrompt(in: &ctx, rect: hwRect, title: "PAUSED", sub: "Press OPTIONS or Click Resume to Continue", accent: .cyan)
        }
    }

    private func drawSynthwaveHorizon(in ctx: inout GraphicsContext, size: CGSize) {
        let glowAlpha = 0.08 + beatPulse * 0.14
        let sunR: CGFloat = 150
        let sunC = CGPoint(x: size.width * 0.36, y: size.height * 0.28)
        let sunRect = CGRect(x: sunC.x - sunR, y: sunC.y - sunR, width: sunR * 2, height: sunR * 2)
        ctx.fill(
            Path(ellipseIn: sunRect),
            with: .radialGradient(
                Gradient(colors: [Color.pink.opacity(glowAlpha * 1.4), Color.purple.opacity(glowAlpha), .clear]),
                center: sunC,
                startRadius: 10,
                endRadius: sunR
            )
        )
    }

    private func drawHighway(in ctx: inout GraphicsContext, rect: CGRect, input: DsInputState) {
        let hwPath = RoundedRectangle(cornerRadius: 16, style: .continuous).path(in: rect)
        ctx.fill(hwPath, with: .color(Color.black.opacity(0.62)))
        ctx.stroke(hwPath, with: .color(Color.purple.opacity(0.35 + beatPulse * 0.35)), lineWidth: 2)

        let hitY = rect.maxY - 64
        let topY = rect.minY + 14
        let travelH = hitY - topY
        let laneW = rect.width / 4.0

        ctx.drawLayer { layer in
            layer.clip(to: hwPath)

            // 4 Lane vertical guides & active button lane glow
            let laneKinds: [NoteKind] = [.square, .cross, .circle, .triangle]
            for i in 0..<4 {
                let lx = rect.minX + CGFloat(i) * laneW
                let laneR = CGRect(x: lx, y: rect.minY, width: laneW, height: rect.height)
                if laneFlash[i] > 0.01 {
                    layer.fill(Path(laneR), with: .color(laneKinds[i].color.opacity(laneFlash[i] * 0.22)))
                }
                if i > 0 {
                    var sep = Path()
                    sep.move(to: CGPoint(x: lx, y: rect.minY))
                    sep.addLine(to: CGPoint(x: lx, y: rect.maxY))
                    layer.stroke(sep, with: .color(.white.opacity(0.09)), lineWidth: 1)
                }
            }

            // Scrolling horizontal beat grid lines
            let firstBeat = Int(floor(currentBeat - 1))
            let lastBeat = Int(ceil(currentBeat + scrollBeatsVisible))
            for b in firstBeat...lastBeat {
                let beatsAway = Double(b) - currentBeat
                let frac = 1.0 - (beatsAway / scrollBeatsVisible)
                let y = topY + CGFloat(frac) * travelH
                if y >= rect.minY && y <= rect.maxY {
                    var line = Path()
                    line.move(to: CGPoint(x: rect.minX, y: y))
                    line.addLine(to: CGPoint(x: rect.maxX, y: y))
                    let isBar = (b % 4 == 0)
                    layer.stroke(line, with: .color(.white.opacity(isBar ? 0.20 : 0.07)), lineWidth: isBar ? 1.5 : 0.8)
                }
            }

            // Hit Line + 4 Neon Receptor Rings
            var hitLine = Path()
            hitLine.move(to: CGPoint(x: rect.minX, y: hitY))
            hitLine.addLine(to: CGPoint(x: rect.maxX, y: hitY))
            layer.stroke(hitLine, with: .color(.white.opacity(0.35 + beatPulse * 0.25)), lineWidth: 2)

            for i in 0..<4 {
                let kind = laneKinds[i]
                let cx = rect.minX + (CGFloat(i) + 0.5) * laneW
                let flash = laneFlash[i]
                let r: CGFloat = 24 + CGFloat(flash * 5)
                let rr = CGRect(x: cx - r, y: hitY - r, width: r * 2, height: r * 2)
                layer.fill(Path(ellipseIn: rr), with: .color(kind.color.opacity(0.14 + flash * 0.45)))
                layer.stroke(Path(ellipseIn: rr), with: .color(kind.color.opacity(0.75 + flash * 0.25)), lineWidth: 2.2)

                let sym = Text(kind.symbol)
                    .font(.system(size: 18, weight: .black))
                    .foregroundColor(flash > 0.2 ? .white : kind.color)
                layer.draw(layer.resolve(sym), at: CGPoint(x: cx, y: hitY), anchor: .center)
            }

            // Touchpad scratch flash strip
            if swipeBarFlash > 0.01 {
                let sr = CGRect(x: rect.minX + 6, y: hitY - 12, width: rect.width - 12, height: 24)
                layer.fill(RoundedRectangle(cornerRadius: 8).path(in: sr), with: .color(Color.yellow.opacity(swipeBarFlash * 0.4)))
            }

            // Falling Notes (draw full-width/trigger bars first, then crisp lane notes on top)
            for note in notes where !note.judged {
                let beatsAway = note.targetBeat - currentBeat
                guard beatsAway >= -0.45 && beatsAway <= scrollBeatsVisible + 0.2 else { continue }
                let frac = 1.0 - (beatsAway / scrollBeatsVisible)
                let ny = topY + CGFloat(frac) * travelH

                switch note.kind {
                case .touchSwipe:
                    let bar = CGRect(x: rect.minX + 10, y: ny - 13, width: rect.width - 20, height: 26)
                    let p = RoundedRectangle(cornerRadius: 9, style: .continuous).path(in: bar)
                    layer.fill(p, with: .linearGradient(
                        Gradient(colors: [Color(red: 1.0, green: 0.72, blue: 0.1), Color(red: 1.0, green: 0.92, blue: 0.35), Color(red: 1.0, green: 0.72, blue: 0.1)]),
                        startPoint: CGPoint(x: bar.minX, y: bar.midY),
                        endPoint: CGPoint(x: bar.maxX, y: bar.midY)
                    ))
                    layer.stroke(p, with: .color(.white.opacity(0.85)), lineWidth: 1.5)
                    let lbl = Text(note.kind.symbol)
                        .font(.system(size: 11, weight: .black, design: .monospaced))
                        .foregroundColor(.black)
                    layer.draw(layer.resolve(lbl), at: CGPoint(x: bar.midX, y: bar.midY), anchor: .center)

                case .l2BassDrop:
                    let bar = CGRect(x: rect.minX + 10, y: ny - 14, width: rect.width * 0.48 - 10, height: 28)
                    let p = RoundedRectangle(cornerRadius: 9, style: .continuous).path(in: bar)
                    layer.fill(p, with: .color(Color.cyan.opacity(0.82)))
                    layer.stroke(p, with: .color(.white), lineWidth: 1.8)
                    let lbl = Text("▼ L2 BASS DROP")
                        .font(.system(size: 11, weight: .black, design: .monospaced))
                        .foregroundColor(.black)
                    layer.draw(layer.resolve(lbl), at: CGPoint(x: bar.midX, y: bar.midY), anchor: .center)

                case .r2BassDrop:
                    let bar = CGRect(x: rect.midX + 2, y: ny - 14, width: rect.width * 0.48 - 12, height: 28)
                    let p = RoundedRectangle(cornerRadius: 9, style: .continuous).path(in: bar)
                    layer.fill(p, with: .color(Color.orange.opacity(0.85)))
                    layer.stroke(p, with: .color(.white), lineWidth: 1.8)
                    let lbl = Text("R2 BASS DROP ▼")
                        .font(.system(size: 11, weight: .black, design: .monospaced))
                        .foregroundColor(.black)
                    layer.draw(layer.resolve(lbl), at: CGPoint(x: bar.midX, y: bar.midY), anchor: .center)

                case .square, .cross, .circle, .triangle:
                    let cx = rect.minX + (CGFloat(note.kind.laneIndex) + 0.5) * laneW
                    let nr: CGFloat = 21
                    let noteRect = CGRect(x: cx - nr, y: ny - nr, width: nr * 2, height: nr * 2)
                    layer.fill(Path(ellipseIn: noteRect), with: .color(note.kind.color.opacity(0.9)))
                    layer.stroke(Path(ellipseIn: noteRect), with: .color(.white), lineWidth: 2)
                    let sym = Text(note.kind.symbol)
                        .font(.system(size: 17, weight: .black))
                        .foregroundColor(.white)
                    layer.draw(layer.resolve(sym), at: CGPoint(x: cx, y: ny), anchor: .center)
                }
            }

            // Expanding hit shockwaves & sparks
            for b in bursts {
                let rr = CGRect(x: b.x - b.radius, y: b.y - b.radius, width: b.radius * 2, height: b.radius * 2)
                layer.stroke(Path(ellipseIn: rr), with: .color(b.color.opacity(max(0, b.alpha))), lineWidth: 3)
            }
            for sp in sparks {
                let a = max(0, sp.life / sp.maxLife)
                let sr = CGRect(x: sp.x - 2.5, y: sp.y - 2.5, width: 5, height: 5)
                layer.fill(Path(ellipseIn: sr), with: .color(sp.color.opacity(a)))
            }
            for c in callouts {
                let txt = Text(c.text)
                    .font(.system(size: 12, weight: .black, design: .monospaced))
                    .foregroundColor(c.color.opacity(max(0, c.alpha)))
                layer.draw(layer.resolve(txt), at: CGPoint(x: c.x, y: c.y), anchor: .center)
            }

            // Live Touchpad cursor dot at bottom of highway when finger is touching
            if input.touch.0.active {
                let tx = rect.minX + CGFloat(input.touch.0.x) / 1920.0 * rect.width
                let ty = rect.maxY - 22 + (CGFloat(input.touch.0.y) / 1080.0 - 0.5) * 18
                let dotR: CGFloat = 6
                layer.fill(Path(ellipseIn: CGRect(x: tx - dotR, y: ty - dotR, width: dotR * 2, height: dotR * 2)), with: .color(.yellow))
            }
        }
    }

    private func drawSideScoreboard(in ctx: inout GraphicsContext, rect: CGRect, input: DsInputState) {
        let p = RoundedRectangle(cornerRadius: 16, style: .continuous).path(in: rect)
        ctx.fill(p, with: .color(Color.black.opacity(0.5)))
        ctx.stroke(p, with: .color(.white.opacity(0.12)), lineWidth: 1)

        // Combo & Streak Multiplier
        let multColor: Color = streakMultiplier >= 5 ? .yellow : (streakMultiplier >= 3 ? .pink : .cyan)
        let comboTitle = Text("COMBO STREAK")
            .font(.system(size: 10, weight: .black, design: .monospaced))
            .foregroundColor(.secondary)
        ctx.draw(ctx.resolve(comboTitle), at: CGPoint(x: rect.midX, y: rect.minY + 26), anchor: .center)

        let comboNum = Text("\(combo)")
            .font(.system(size: 54, weight: .black, design: .monospaced))
            .foregroundColor(.white)
        ctx.draw(ctx.resolve(comboNum), at: CGPoint(x: rect.midX, y: rect.minY + 66), anchor: .center)

        let multBadge = Text("\(streakMultiplier)x MULTIPLIER")
            .font(.system(size: 13, weight: .black, design: .monospaced))
            .foregroundColor(multColor)
        ctx.draw(ctx.resolve(multBadge), at: CGPoint(x: rect.midX, y: rect.minY + 106), anchor: .center)

        // 5 Player LEDs Streak Multiplier Strip
        let ledY = rect.minY + 132
        let spacing: CGFloat = 28
        let startX = rect.midX - 2.0 * spacing
        for i in 0..<5 {
            let on = i < streakMultiplier
            let lr = CGRect(x: startX + CGFloat(i) * spacing - 9, y: ledY, width: 18, height: 7)
            ctx.fill(RoundedRectangle(cornerRadius: 3.5).path(in: lr), with: .color(on ? .white : .white.opacity(0.14)))
        }
        let ledSub = Text("PLAYER LEDS (1x – 5x)")
            .font(.system(size: 9, weight: .bold, design: .monospaced))
            .foregroundColor(.secondary)
        ctx.draw(ctx.resolve(ledSub), at: CGPoint(x: rect.midX, y: ledY + 20), anchor: .center)

        // Accuracy & Judge Breakdown
        let total = perfectCount + greatCount + missCount
        let acc = total == 0 ? 100.0 : (Double(perfectCount) + 0.6 * Double(greatCount)) / Double(total) * 100.0
        let rows: [(String, String, Color)] = [
            ("SCORE", "\(score)", .cyan),
            ("ACCURACY", String(format: "%.1f%%", acc), .green),
            ("PERFECT (+300)", "\(perfectCount)", .yellow),
            ("GREAT (+150)", "\(greatCount)", .mint),
            ("MISS", "\(missCount)", .red),
        ]
        for (idx, row) in rows.enumerated() {
            let y = rect.minY + 186 + CGFloat(idx) * 32
            let rr = CGRect(x: rect.minX + 14, y: y, width: rect.width - 28, height: 26)
            ctx.fill(RoundedRectangle(cornerRadius: 7).path(in: rr), with: .color(.white.opacity(0.05)))
            let l = Text(row.0).font(.system(size: 10, weight: .bold, design: .monospaced)).foregroundColor(.white.opacity(0.75))
            ctx.draw(ctx.resolve(l), at: CGPoint(x: rr.minX + 10, y: rr.midY), anchor: .leading)
            let v = Text(row.1).font(.system(size: 12, weight: .black, design: .monospaced)).foregroundColor(row.2)
            ctx.draw(ctx.resolve(v), at: CGPoint(x: rr.maxX - 10, y: rr.midY), anchor: .trailing)
        }

        // L2 / R2 Bass Drop Trigger Arming Indicators
        let trigY = rect.maxY - 90
        let trigW = (rect.width - 36) / 2.0
        drawTriggerArmBox(
            in: &ctx,
            rect: CGRect(x: rect.minX + 14, y: trigY, width: trigW, height: 68),
            title: "L2 BASS",
            armed: l2BassVibActive,
            pull: input.l2,
            accent: .cyan
        )
        drawTriggerArmBox(
            in: &ctx,
            rect: CGRect(x: rect.minX + 22 + trigW, y: trigY, width: trigW, height: 68),
            title: "R2 BASS",
            armed: r2BassVibActive,
            pull: input.r2,
            accent: .orange
        )
    }

    private func drawTriggerArmBox(in ctx: inout GraphicsContext, rect: CGRect, title: String, armed: Bool, pull: UInt8, accent: Color) {
        let p = RoundedRectangle(cornerRadius: 10, style: .continuous).path(in: rect)
        ctx.fill(p, with: .color(armed ? accent.opacity(0.22) : Color.white.opacity(0.05)))
        ctx.stroke(p, with: .color(armed ? accent : .white.opacity(0.12)), lineWidth: armed ? 1.8 : 1)

        let t = Text(title).font(.system(size: 10, weight: .black, design: .monospaced)).foregroundColor(armed ? accent : .secondary)
        ctx.draw(ctx.resolve(t), at: CGPoint(x: rect.midX, y: rect.minY + 16), anchor: .center)

        let st = Text(armed ? "0x26 PULSING!" : "READY")
            .font(.system(size: 9, weight: .black, design: .monospaced))
            .foregroundColor(armed ? .white : .secondary)
        ctx.draw(ctx.resolve(st), at: CGPoint(x: rect.midX, y: rect.minY + 34), anchor: .center)

        let barBg = CGRect(x: rect.minX + 10, y: rect.maxY - 16, width: rect.width - 20, height: 6)
        ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: barBg), with: .color(.white.opacity(0.1)))
        let fill = CGRect(x: barBg.minX, y: barBg.minY, width: barBg.width * CGFloat(pull) / 255.0, height: 6)
        ctx.fill(RoundedRectangle(cornerRadius: 3).path(in: fill), with: .color(accent))
    }

    private func drawCenterPrompt(in ctx: inout GraphicsContext, rect: CGRect, title: String, sub: String, accent: Color) {
        let box = CGRect(x: rect.midX - 185, y: rect.midY - 50, width: 370, height: 100)
        let p = RoundedRectangle(cornerRadius: 14, style: .continuous).path(in: box)
        ctx.fill(p, with: .color(Color.black.opacity(0.82)))
        ctx.stroke(p, with: .color(accent), lineWidth: 2)

        let t = Text(title).font(.system(size: 24, weight: .black, design: .rounded)).foregroundColor(accent)
        ctx.draw(ctx.resolve(t), at: CGPoint(x: box.midX, y: box.midY - 14), anchor: .center)

        let s = Text(sub).font(.system(size: 11, weight: .bold, design: .monospaced)).foregroundColor(.white)
        ctx.draw(ctx.resolve(s), at: CGPoint(x: box.midX, y: box.midY + 20), anchor: .center)
    }
}
