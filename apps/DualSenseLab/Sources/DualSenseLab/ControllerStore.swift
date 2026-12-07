import Foundation
import SwiftUI
import AppKit
import CDualSenseCore

/// Central state & hardware orchestrator for DualSenseLab.
/// Bridges high-frequency native HID & Audio threads with 120 FPS SceneKit (`visualState`)
/// and ~60 Hz throttled SwiftUI telemetry (`telemetry`).
@MainActor
public final class ControllerStore: ObservableObject {

    // MARK: - 120 FPS SceneKit State & Hardware Bridges

    public let visualState = HighSpeedVisualState()
    public let hidBridge = HIDBridge()
    public let audioEngine: AudioEngine

    // MARK: - Published Telemetry & Feature Reports

    @Published public var telemetry = LiveTelemetry()
    @Published public var imuCalibration = DsImuCalibration()
    @Published public var pairingInfo = DsPairingInfo()
    @Published public var multiPairingInfo = DsMultiPairingInfo()
    @Published public var firmwareInfo = DsFirmwareInfo()
    @Published public var hardwareInfo = DsHardwareInfo()
    @Published public var rawFeatureReports: [UInt8: [UInt8]] = [:]

    // MARK: - Navigation & Global Streaming Mode

    @Published public var selectedTab: LabTab = .showcase3D {
        didSet {
            let newTab = selectedTab
            runtime.withLock { rt in
                rt.selectedTab = newTab
            }
            if oldValue == .triggerScenarios && newTab != .triggerScenarios {
                stopScenarioEffects(restoreTriggers: newTab != .triggerLab)
            }
            if oldValue == .games && newTab != .games {
                resetGameHardware()
            }
            if newTab == .triggerLab {
                applyTriggerLab()
            }
        }
    }

    @Published public var selectedGame: ArcadeGame = .marbles

    @Published public var activeAudioSource: ActiveAudioSource = .marbles {
        didSet {
            syncAudioConfigSnapshot()
        }
    }

    @Published public var btDoubleFrameMode: Bool = true {
        didSet {
            audioEngine.btDoubleFrameMode = btDoubleFrameMode
        }
    }

    @Published public var btBufferLength: Int = 56 {
        didSet {
            audioEngine.btBufferLength = UInt8(max(16, min(96, btBufferLength)))
        }
    }

    @Published public var mirrorToMacAudio: Bool = false {
        didSet {
            audioEngine.mirrorToMacAudio = mirrorToMacAudio
        }
    }

    // MARK: - 3D & Marbles Controls

    @Published public var showMarbleChamber: Bool = true {
        didSet {
            let show = showMarbleChamber
            visualState.withLock { $0.showMarbleChamber = show }
        }
    }

    @Published public var followImuOrientation: Bool = true {
        didSet {
            let follow = followImuOrientation
            visualState.withLock { $0.followImuOrientation = follow }
        }
    }

    @Published public var marbleCount: Int = 8
    @Published public var marbleMaterial: MarbleMaterial = .steel
    @Published public var marbleBounciness: Float = 0.72
    @Published public var marbleFriction: Float = 0.08
    @Published public var marbleHapticGain: Float = 1.15
    @Published public var marbleSpeakerGain: Float = 0.85

    // MARK: - Trigger Scenarios (Armory, Supercar, Safecracker)

    @Published public var activeScenario: TriggerScenario = .armory

    // Armory
    @Published public var selectedWeapon: ArmoryWeapon = .pistol
    @Published public var ammoCount: Int = 12
    @Published public var shotsFired: Int = 0
    @Published public var lastShotFlash: Double = 0

    // Supercar
    @Published public var carSpeedKmh: Float = 0
    @Published public var carRpm: Float = 900
    @Published public var carGear: Int = 1
    @Published public var carAbsActive: Bool = false

    // Safecracker
    @Published public var safeCombo: [Int] = [3, 7, 5]
    @Published public var safePinIndex: Int = 0
    @Published public var safeUnlocked: Bool = false
    @Published public var safeCurrentZone: Int = 0
    @Published public var safeOnTarget: Bool = false

    // MARK: - Trigger Lab (All 13 Modes)

    @Published public var mirrorTriggers: Bool = false {
        didSet {
            if mirrorTriggers {
                l2Spec = r2Spec
                applyTriggerLab()
            }
        }
    }
    @Published public var r2Spec: DsTriggerSpec = ControllerStore.makeTriggerSpec()
    @Published public var l2Spec: DsTriggerSpec = ControllerStore.makeTriggerSpec()
    @Published public var triggerPowerReduction: Int = 0

    // MARK: - Haptics & Rumble Lab

    @Published public var rumbleLeft: Double = 0
    @Published public var rumbleRight: Double = 0
    @Published public var useRumbleV2: Bool = true
    @Published public var hapticPowerReduction: Int = 0
    @Published public var hapticLPF: Bool = true

    @Published public var synthMode: UInt8 = UInt8(DS_SYNTH_FOOTSTEPS)
    @Published public var synthParam1: Float = 120
    @Published public var synthParam2: Float = 1
    @Published public var synthParam3: Float = 0.5
    @Published public var synthGainL: Float = 1.0
    @Published public var synthGainR: Float = 1.0

    // MARK: - Audio & Mic Lab

    @Published public var audioOutputMode: Int = 0 // 0=Speaker, 1=Headphones, 2=Both
    @Published public var speakerVolume: Double = 88
    @Published public var headphoneVolume: Double = 110
    @Published public var speakerPreampGain: Int = 2
    @Published public var micVolume: Double = 52
    @Published public var micMuted: Bool = false
    @Published public var micSelect: Int = 0
    @Published public var echoCancellation: Bool = false
    @Published public var noiseCancellation: Bool = true
    @Published public var beamforming: Bool = true
    @Published public var btMicDuplexEnabled: Bool = false

    @Published public var testTonePlaying: Bool = false
    @Published public var testToneFreq: Float = 440 {
        didSet { syncAudioConfigSnapshot() }
    }
    @Published public var testTonePan: Float = 0 {
        didSet { syncAudioConfigSnapshot() }
    }

    @Published public var loadedAudioFileName: String? = nil
    @Published public var audioFilePlaying: Bool = false
    @Published public var subEnabled: Bool = true {
        didSet { syncAudioConfigSnapshot() }
    }
    @Published public var subCutoffHz: Float = 200 {
        didSet { syncAudioConfigSnapshot() }
    }
    @Published public var subGain: Float = 2.6 {
        didSet { syncAudioConfigSnapshot() }
    }
    @Published public var subAmpCap: Int = 96 {
        didSet { syncAudioConfigSnapshot() }
    }

    @Published public var isRecordingMic: Bool = false
    @Published public var hasRecordedClip: Bool = false
    @Published public var isPlayingMicClip: Bool = false

    // MARK: - Lighting Lab

    @Published public var lightbarColor: Color = Color(red: 0.0, green: 0.55, blue: 1.0)
    @Published public var lightbarR: Double = 0
    @Published public var lightbarG: Double = 140
    @Published public var lightbarB: Double = 255
    @Published public var lightbarAnim: String = "Static" {
        didSet {
            if lightbarAnim == "Static" {
                applyLighting()
            }
        }
    }
    @Published public var playerLedsMask: UInt8 = 0x04
    @Published public var playerLedsInstant: Bool = true
    @Published public var ledBrightness: UInt8 = 0
    @Published public var muteLedMode: UInt8 = 0

    // MARK: - Hardware & RE Lab

    @Published public var powerSaveTouch: Bool = false
    @Published public var powerSaveMotion: Bool = false
    @Published public var powerSaveHaptics: Bool = false
    @Published public var powerSaveAudio: Bool = false

    // MARK: - Thread-Safe Runtime Engine & Staging

    private final class RuntimeState: @unchecked Sendable {
        let imuLock = NSLock()
        var imuFilter: OpaquePointer?

        let marbleLock = NSLock()
        var marbleEngine: OpaquePointer?

        let synthLock = NSLock()
        var synthEngine: OpaquePointer?

        let lock = NSLock()
        var connected = false
        var selectedTab: LabTab = .showcase3D
        var activeAudioSource: ActiveAudioSource = .marbles

        // Audio DSP snapshot
        var testTonePlaying = false
        var testToneFreq: Float = 440
        var testTonePan: Float = 0
        var testTonePhase: Double = 0
        var audioFilePlaying = false
        var subEnabled = true
        var subCutoffHz: Float = 200
        var subGain: Float = 2.6
        var subAmpCap: UInt8 = 96

        // User lightbar baseline for reactive flashes
        var baseLightbarR: UInt8 = 0
        var baseLightbarG: UInt8 = 140
        var baseLightbarB: UInt8 = 255
        var triggerPowerReduction: UInt8 = 0
        var hapticPowerReduction: UInt8 = 0
        var hapticLPF: Bool = true

        // Scenario real-time state (evaluated on HID thread)
        var activeScenario: TriggerScenario = .armory
        var selectedWeapon: ArmoryWeapon = .pistol
        var ammoCount: Int = 12
        var shotsFired: Int = 0
        var shotFlash: Double = 0
        var armoryShotFiredThisPull = false
        var bowArmed = false
        var lastBowCreakNs: UInt64 = 0
        var lastSmgShotNs: UInt64 = 0

        var carSpeedKmh: Float = 0
        var carRpm: Float = 900
        var carGear: Int = 1
        var carAbsActive = false
        var lastAbsPulseNs: UInt64 = 0
        var lastSupercarTxNs: UInt64 = 0
        var lastCarAbsSent = false
        var lastCarShiftBucket = -1

        var safeCombo: [Int] = [3, 7, 5]
        var safePinIndex: Int = 0
        var safeUnlocked = false
        var safeCurrentZone: Int = 0
        var safeOnTarget = false
        var prevSafeZone: Int = -1

        // HID edge tracking
        var prevButtons: UInt32 = 0
        var prevR2: UInt8 = 0
        var prevR2ForceStatus: UInt8 = 0
        var lastInputStepNs: UInt64 = 0

        // Touchpad stroke tracking
        var touch0Active = false
        var touch0TrackId: UInt8 = 0
        var touch1Active = false
        var touch1TrackId: UInt8 = 0
        var recoilResetWorkItem: DispatchWorkItem?

        deinit {
            freeNativeHandles()
        }

        func freeNativeHandles() {
            lock.lock()
            recoilResetWorkItem?.cancel()
            recoilResetWorkItem = nil
            lock.unlock()

            imuLock.lock()
            if let f = imuFilter {
                ds_imu_free(f)
                imuFilter = nil
            }
            imuLock.unlock()

            marbleLock.lock()
            if let m = marbleEngine {
                ds_marbles_free(m)
                marbleEngine = nil
            }
            marbleLock.unlock()

            synthLock.lock()
            if let s = synthEngine {
                ds_synth_free(s)
                synthEngine = nil
            }
            synthLock.unlock()
        }

        func withLock<T>(_ body: (RuntimeState) -> T) -> T {
            lock.lock()
            defer { lock.unlock() }
            return body(self)
        }
    }

    private final class TelemetryStaging: @unchecked Sendable {
        let lock = NSLock()
        var flushScheduled = false
        var lastFlushNs: UInt64 = 0

        var input = DsInputState()
        var imu = DsImuOutput()
        var marbles = DsMarbleSnapshot()
        var hasNewHidState = false

        var stats = HidInputStats()
        var lastRawInput: [UInt8] = []
        var prevRawInput: [UInt8] = []
        var lastRawOutput: [UInt8] = []
        var hasNewOutputHex = false

        var hapticLevelL: Float = 0
        var hapticLevelR: Float = 0
        var speakerLevel: Float = 0
        var hapticScopeL: [Float] = Array(repeating: 0, count: 64)
        var hapticScopeR: [Float] = Array(repeating: 0, count: 64)
        var lastAudioScopeNs: UInt64 = 0
        var hasNewAudioLevels = false

        var micLevel: Float = 0
        var micScope: [Float] = Array(repeating: 0, count: 64)
        var hasNewMicMetrics = false

        var keepAlivePings: UInt64 = 0
        var btAudioPacketsSent: UInt64 = 0
        var btWriteLatencyMs: Double = 0
        var btMicPacketsReceived: UInt64 = 0

        // Scenario UI mirror
        var scenarioDirty = false
        var ammoCount: Int = 12
        var shotsFired: Int = 0
        var shotFlash: Double = 0
        var carSpeedKmh: Float = 0
        var carRpm: Float = 900
        var carGear: Int = 1
        var carAbsActive = false
        var safePinIndex: Int = 0
        var safeUnlocked = false
        var safeCurrentZone: Int = 0
        var safeOnTarget = false
        var toggleMicMuteRequested = false
    }

    private let runtime = RuntimeState()
    private let staging = TelemetryStaging()
    private let audioWorkQueue = DispatchQueue(label: "ds.store.audiofx", qos: .userInteractive)
    private var uiAnimationTimer: Timer?
    private var rumblePulseWorkItem: DispatchWorkItem?
    private var gameRumbleResetWorkItem: DispatchWorkItem?
    private var lastGameL2Encoded: [UInt8]? = nil
    private var lastGameR2Encoded: [UInt8]? = nil
    private var lastGameLightbarRGB: (UInt8, UInt8, UInt8)? = nil
    private var lastGameLightbarTxTime: TimeInterval = 0
    private var lastGamePlayerLedsMask: UInt8? = nil
    private var isShutDown = false
    private var prevRumbleWasActive = false
    private var lastDynamicLightbarTxTime: TimeInterval = 0
    private var offlineMarbleUiTick: Int = 0
    private var suppressColorPickerSyncUntil: Date = .distantPast

    // MARK: - Init & Shutdown

    public init() {
        self.audioEngine = AudioEngine(hidBridge: hidBridge)

        runtime.imuFilter = ds_imu_new()
        runtime.marbleEngine = ds_marbles_new(UInt32(marbleCount))
        runtime.synthEngine = ds_synth_new()

        applyMarbleConfig()
        applySynthConfig()
        syncAudioConfigSnapshot()

        wireCallbacks()
        hidBridge.start()
        audioEngine.start()
        startUiAnimationTimer()
    }

    deinit {
        // Native C handles are owned and freed by `RuntimeState.deinit` and `shutdown()`.
    }

    public func shutdown() {
        guard !isShutDown else { return }
        isShutDown = true

        uiAnimationTimer?.invalidate()
        uiAnimationTimer = nil
        rumblePulseWorkItem?.cancel()
        gameRumbleResetWorkItem?.cancel()

        audioEngine.stop()
        if hidBridge.isConnected {
            var offSpec = DsOutputSpec()
            offSpec.update_rumble = true
            offSpec.audio_haptics_mode = true
            offSpec.motor_left = 0
            offSpec.motor_right = 0
            offSpec.update_r2_trigger = true
            offSpec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            offSpec.update_l2_trigger = true
            offSpec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            offSpec.release_leds = true
            _ = hidBridge.sendStateOutput(offSpec, bypassAudioEmbed: true)
        }

        hidBridge.stop()
        runtime.freeNativeHandles()
    }

    // MARK: - Callback Wiring

    private func wireCallbacks() {
        hidBridge.onConnectionChanged = { [weak self] info in
            self?.handleConnectionChanged(info)
        }

        hidBridge.onInputReport = { [weak self] input, rawBytes, stats in
            self?.handleHidInput(input: input, rawBytes: rawBytes, stats: stats)
        }

        hidBridge.onBtMicOpus = { [weak self] opusData in
            self?.audioEngine.feedBtMicOpus(opusData)
        }

        hidBridge.onKeepAliveSent = { [weak self] totalPings in
            guard let self = self else { return }
            self.staging.lock.lock()
            self.staging.keepAlivePings = totalPings
            self.staging.lock.unlock()
            self.scheduleStagingFlush()
        }

        hidBridge.onFeatureReportsRefreshed = { [weak self] rawMap, cal, pair, multi, fw, hw in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.rawFeatureReports = rawMap
                self.imuCalibration = cal
                self.pairingInfo = pair
                self.multiPairingInfo = multi
                self.firmwareInfo = fw
                self.hardwareInfo = hw

                self.runtime.imuLock.withLock {
                    if let f = self.runtime.imuFilter {
                        var c = cal
                        ds_imu_set_calibration(f, &c)
                    }
                }
            }
        }

        audioEngine.renderCallback = { [weak self] spk512, hap512, btHap64 in
            self?.renderAudioBlock(speaker512: spk512, haptic512: hap512, btHaptic64: btHap64)
        }

        audioEngine.onBtAudioPacketSent = { [weak self] count, latencyMs in
            guard let self = self else { return }
            self.staging.lock.lock()
            self.staging.btAudioPacketsSent = count
            self.staging.btWriteLatencyMs = latencyMs
            self.staging.lock.unlock()
            self.scheduleStagingFlush()
        }

        audioEngine.onMicMetrics = { [weak self] level, scope64 in
            guard let self = self else { return }
            self.staging.lock.lock()
            self.staging.micLevel = level
            self.staging.micScope = scope64
            self.staging.hasNewMicMetrics = true
            self.staging.lock.unlock()
            self.scheduleStagingFlush()
        }

        audioEngine.onBtMicFrameDecoded = { [weak self] totalFrames in
            guard let self = self else { return }
            self.staging.lock.lock()
            self.staging.btMicPacketsReceived = totalFrames
            self.staging.lock.unlock()
            self.scheduleStagingFlush()
        }

        audioEngine.onClipPlaybackFinished = { [weak self] in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.isPlayingMicClip = false
                self.syncAudioConfigSnapshot()
            }
        }

        audioEngine.onRecordingAutoStopped = { [weak self] hasClip in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.isRecordingMic = false
                self.hasRecordedClip = hasClip
            }
        }
    }

    private nonisolated func handleConnectionChanged(_ info: HidConnectionInfo) {
        runtime.withLock { rt in
            rt.connected = info.connected
            rt.prevButtons = 0
            rt.prevR2 = 0
            rt.prevR2ForceStatus = 0
            rt.lastInputStepNs = 0
            rt.touch0Active = false
            rt.touch1Active = false
        }

        if info.connected && info.imuCalibration.valid {
            runtime.imuLock.lock()
            if let f = runtime.imuFilter {
                var cal = info.imuCalibration
                ds_imu_set_calibration(f, &cal)
            }
            runtime.imuLock.unlock()
        }

        audioEngine.setTransportState(transport: info.transport)

        Task { @MainActor [weak self] in
            guard let self = self else { return }
            self.telemetry.connected = info.connected
            self.telemetry.transport = info.transport
            self.telemetry.productName = info.productName
            self.telemetry.isEdge = info.isEdge
            self.rawFeatureReports = info.rawFeatureReports

            if info.connected {
                self.imuCalibration = info.imuCalibration
                self.pairingInfo = info.pairingInfo
                self.multiPairingInfo = info.multiPairingInfo
                self.firmwareInfo = info.firmwareInfo
                self.hardwareInfo = info.hardwareInfo

                self.applyAudioSettings()
                self.applyLighting()
                self.applyPowerSave()
                if self.selectedTab == .triggerScenarios {
                    self.activateScenario(self.activeScenario)
                } else if self.selectedTab == .triggerLab {
                    self.applyTriggerLab()
                }
            } else {
                self.telemetry.pollRateHz = 0
                self.telemetry.rttMs = 0
                self.telemetry.btWriteLatencyMs = 0
                self.telemetry.keepAlivePings = 0
                self.telemetry.btAudioPacketsSent = 0
                self.telemetry.btMicPacketsReceived = 0
            }
        }
    }

    // MARK: - High-Frequency HID Input Handler (HID RunLoop Thread)

    private nonisolated func handleHidInput(input: DsInputState, rawBytes: [UInt8], stats: HidInputStats) {
        var mutableInput = input
        var imuOut = DsImuOutput()

        // 1. Update 6-DOF IMU Madgwick Filter
        runtime.imuLock.lock()
        if let f = runtime.imuFilter {
            ds_imu_update(f, &mutableInput, &imuOut)
        }
        runtime.imuLock.unlock()

        // 2. Step Marbles Physics under calibrated gravity + gyro
        var marbleSnap = DsMarbleSnapshot()
        let dt = (imuOut.dt_sec > 0.0001 && imuOut.dt_sec < 0.05) ? imuOut.dt_sec : 0.004
        runtime.marbleLock.lock()
        if let m = runtime.marbleEngine {
            ds_marbles_step(
                m,
                imuOut.accel_g.0, imuOut.accel_g.1, imuOut.accel_g.2,
                imuOut.gyro_dps.0, imuOut.gyro_dps.1, imuOut.gyro_dps.2,
                dt
            )
            ds_marbles_get_snapshot(m, &marbleSnap)
        }
        runtime.marbleLock.unlock()

        // 3. Update 120 FPS SceneKit VisualState immediately on HID thread
        visualState.withLock { vs in
            vs.input = mutableInput
            vs.imu = imuOut
            vs.marbles = marbleSnap
            vs.l2TensionGlow = Float(mutableInput.l2) / 255.0 * (mutableInput.l2_force_status > 0 ? 1.0 : 0.35)
            vs.r2TensionGlow = Float(mutableInput.r2) / 255.0 * (mutableInput.r2_force_status > 0 ? 1.0 : 0.35)
            updateTouchTrailsLocked(vs: vs, input: mutableInput)
        }

        // 4. Evaluate button edges, mute toggle, and real-time trigger scenarios
        evaluateInputInteractions(input: mutableInput)

        // 5. Stage telemetry for ~60 Hz SwiftUI refresh
        staging.lock.lock()
        staging.input = mutableInput
        staging.imu = imuOut
        staging.marbles = marbleSnap
        staging.stats = stats
        if staging.lastRawInput != rawBytes {
            staging.prevRawInput = staging.lastRawInput
            staging.lastRawInput = rawBytes
        }
        staging.hasNewHidState = true
        staging.lock.unlock()

        scheduleStagingFlush()
    }

    private nonisolated func updateTouchTrailsLocked(vs: HighSpeedVisualState, input: DsInputState) {
        runtime.lock.lock()
        defer { runtime.lock.unlock() }

        let t0 = input.touch.0
        if t0.active {
            let pt = CGPoint(x: CGFloat(t0.x), y: CGFloat(t0.y))
            if !runtime.touch0Active || runtime.touch0TrackId != t0.tracking_id {
                if !vs.activeStroke0.isEmpty {
                    vs.touchTrails.append(vs.activeStroke0)
                    if vs.touchTrails.count > 64 {
                        vs.touchTrails.removeFirst(vs.touchTrails.count - 64)
                    }
                    vs.activeStroke0.removeAll(keepingCapacity: true)
                }
                runtime.touch0Active = true
                runtime.touch0TrackId = t0.tracking_id
            }
            if let last = vs.activeStroke0.last {
                let dx = pt.x - last.x
                let dy = pt.y - last.y
                if (dx * dx + dy * dy) >= 4.0 {
                    vs.activeStroke0.append(pt)
                    vs.touchDirtyVersion &+= 1
                }
            } else {
                vs.activeStroke0.append(pt)
                vs.touchDirtyVersion &+= 1
            }
        } else if runtime.touch0Active {
            runtime.touch0Active = false
            if !vs.activeStroke0.isEmpty {
                vs.touchTrails.append(vs.activeStroke0)
                if vs.touchTrails.count > 64 {
                    vs.touchTrails.removeFirst(vs.touchTrails.count - 64)
                }
                vs.activeStroke0.removeAll(keepingCapacity: true)
                vs.touchDirtyVersion &+= 1
            }
        }

        let t1 = input.touch.1
        if t1.active {
            let pt = CGPoint(x: CGFloat(t1.x), y: CGFloat(t1.y))
            if !runtime.touch1Active || runtime.touch1TrackId != t1.tracking_id {
                if !vs.activeStroke1.isEmpty {
                    vs.touchTrails.append(vs.activeStroke1)
                    if vs.touchTrails.count > 64 {
                        vs.touchTrails.removeFirst(vs.touchTrails.count - 64)
                    }
                    vs.activeStroke1.removeAll(keepingCapacity: true)
                }
                runtime.touch1Active = true
                runtime.touch1TrackId = t1.tracking_id
            }
            if let last = vs.activeStroke1.last {
                let dx = pt.x - last.x
                let dy = pt.y - last.y
                if (dx * dx + dy * dy) >= 4.0 {
                    vs.activeStroke1.append(pt)
                    vs.touchDirtyVersion &+= 1
                }
            } else {
                vs.activeStroke1.append(pt)
                vs.touchDirtyVersion &+= 1
            }
        } else if runtime.touch1Active {
            runtime.touch1Active = false
            if !vs.activeStroke1.isEmpty {
                vs.touchTrails.append(vs.activeStroke1)
                if vs.touchTrails.count > 64 {
                    vs.touchTrails.removeFirst(vs.touchTrails.count - 64)
                }
                vs.activeStroke1.removeAll(keepingCapacity: true)
                vs.touchDirtyVersion &+= 1
            }
        }
    }

    private nonisolated func evaluateInputInteractions(input: DsInputState) {
        let nowNs = DispatchTime.now().uptimeNanoseconds

        runtime.lock.lock()
        let prevBtns = runtime.prevButtons
        let curBtns = input.buttons
        let risingBtns = curBtns & ~prevBtns
        runtime.prevButtons = curBtns

        let tab = runtime.selectedTab
        let scenario = runtime.activeScenario
        let prevR2 = runtime.prevR2
        let prevR2Status = runtime.prevR2ForceStatus
        runtime.prevR2 = input.r2
        runtime.prevR2ForceStatus = input.r2_force_status

        let dtSec: Float
        if runtime.lastInputStepNs != 0 && nowNs > runtime.lastInputStepNs {
            dtSec = min(0.03, max(0.001, Float(nowNs - runtime.lastInputStepNs) / 1_000_000_000.0))
        } else {
            dtSec = 0.004
        }
        runtime.lastInputStepNs = nowNs

        // Physical Mic Mute button edge detection (all tabs)
        let mutePressedRising = (risingBtns & UInt32(DS_BTN_MIC_MUTE)) != 0
        runtime.lock.unlock()

        if mutePressedRising {
            staging.lock.lock()
            staging.toggleMicMuteRequested = true
            staging.lock.unlock()
            scheduleStagingFlush()
        }

        // Touchpad click tactile feedback when in 3D Showcase
        if tab == .showcase3D && (risingBtns & UInt32(DS_BTN_TOUCHPAD)) != 0 {
            let pan = Float(input.touch.0.active ? (Double(input.touch.0.x) / 960.0 - 1.0) : 0.0)
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, UInt8(DS_EVT_TOUCHPAD_CLICK), 0.75, pan)
            }
            runtime.synthLock.unlock()
        }

        guard tab == .triggerScenarios else { return }

        switch scenario {
        case .armory:
            evaluateArmory(input: input, risingBtns: risingBtns, prevR2: prevR2, prevR2Status: prevR2Status, nowNs: nowNs)
        case .supercar:
            evaluateSupercar(input: input, risingBtns: risingBtns, dtSec: dtSec, nowNs: nowNs)
        case .safecracker:
            evaluateSafecracker(input: input, risingBtns: risingBtns)
        }
    }

    // MARK: - Scenario Runtime Evaluators (HID Thread)

    private nonisolated func evaluateArmory(
        input: DsInputState,
        risingBtns: UInt32,
        prevR2: UInt8,
        prevR2Status: UInt8,
        nowNs: UInt64
    ) {
        if (risingBtns & UInt32(DS_BTN_SQUARE)) != 0 {
            Task { @MainActor [weak self] in
                self?.reloadWeapon()
            }
            return
        }

        runtime.lock.lock()
        let weapon = runtime.selectedWeapon
        var ammo = runtime.ammoCount
        var shots = runtime.shotsFired
        var firedEvent: UInt8? = nil
        var fireIntensity: Float = 1.0
        var recoilLeft: UInt8 = 0
        var recoilRight: UInt8 = 0
        var flashColor: (UInt8, UInt8, UInt8) = (255, 130, 10)
        var bowCreak = false

        switch weapon {
        case .pistol:
            if input.r2 < 100 {
                runtime.armoryShotFiredThisPull = false
            }
            let breakHit = (input.r2 >= 185 && prevR2 < 185) || (input.r2_force_status == 2 && prevR2Status != 2)
            if breakHit && !runtime.armoryShotFiredThisPull && ammo > 0 {
                runtime.armoryShotFiredThisPull = true
                ammo -= 1
                shots += 1
                runtime.ammoCount = ammo
                runtime.shotsFired = shots
                runtime.shotFlash = 1.0
                firedEvent = UInt8(DS_EVT_PISTOL_SHOT)
                fireIntensity = 1.0
                recoilLeft = 175
                recoilRight = 230
                flashColor = (255, 145, 25)
            }

        case .shotgun:
            if input.r2 < 95 {
                runtime.armoryShotFiredThisPull = false
            }
            let breakHit = (input.r2 >= 195 && prevR2 < 195) || (input.r2_force_status == 2 && prevR2Status != 2)
            if breakHit && !runtime.armoryShotFiredThisPull && ammo > 0 {
                runtime.armoryShotFiredThisPull = true
                ammo -= 1
                shots += 1
                runtime.ammoCount = ammo
                runtime.shotsFired = shots
                runtime.shotFlash = 1.0
                firedEvent = UInt8(DS_EVT_SHOTGUN_BLAST)
                fireIntensity = 1.0
                recoilLeft = 255
                recoilRight = 255
                flashColor = (255, 70, 15)
            }

        case .smg:
            if input.r2 > 140 && ammo > 0 {
                if nowNs &- runtime.lastSmgShotNs >= 95_000_000 { // ~10.5 RPS
                    runtime.lastSmgShotNs = nowNs
                    ammo -= 1
                    shots += 1
                    runtime.ammoCount = ammo
                    runtime.shotsFired = shots
                    runtime.shotFlash = 0.95
                    firedEvent = UInt8(DS_EVT_MACHINE_GUN)
                    fireIntensity = 0.9
                    recoilLeft = 140
                    recoilRight = 185
                    flashColor = (255, 200, 40)
                }
            }

        case .bow:
            if input.r2 >= 150 {
                runtime.bowArmed = true
            }
            if input.r2 > 75 && input.r2 > prevR2 &+ 2 && (nowNs &- runtime.lastBowCreakNs >= 140_000_000) {
                runtime.lastBowCreakNs = nowNs
                bowCreak = true
            }
            if runtime.bowArmed && input.r2 < 70 && ammo > 0 {
                runtime.bowArmed = false
                ammo -= 1
                shots += 1
                runtime.ammoCount = ammo
                runtime.shotsFired = shots
                runtime.shotFlash = 0.9
                firedEvent = UInt8(DS_EVT_BOW_RELEASE)
                fireIntensity = 1.0
                recoilLeft = 155
                recoilRight = 210
                flashColor = (45, 230, 255)
            }
        }

        let emptyNow = (ammo == 0 && firedEvent != nil)
        let baseRGB = (runtime.baseLightbarR, runtime.baseLightbarG, runtime.baseLightbarB)
        let trigPow = runtime.triggerPowerReduction
        let hapPow = runtime.hapticPowerReduction
        let hapLpf = runtime.hapticLPF
        runtime.lock.unlock()

        if bowCreak {
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, UInt8(DS_EVT_BOW_CREAK), 0.55, 0.2)
            }
            runtime.synthLock.unlock()
        }

        if let evt = firedEvent {
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, evt, fireIntensity, 0.15)
            }
            runtime.synthLock.unlock()

            // Muzzle flash + kickback rumble (brief burst then return to audio_haptics_mode)
            var spec = DsOutputSpec()
            spec.update_rumble = true
            spec.audio_haptics_mode = false
            spec.use_rumble_v2 = true
            spec.motor_left = recoilLeft
            spec.motor_right = recoilRight
            spec.update_lightbar = true
            spec.lightbar_r = flashColor.0
            spec.lightbar_g = flashColor.1
            spec.lightbar_b = flashColor.2
            spec.update_motor_power = true
            spec.trigger_power_reduction = trigPow
            spec.haptic_power_reduction = hapPow
            spec.haptic_low_pass_filter = hapLpf
            if emptyNow {
                spec.update_r2_trigger = true
                spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            }

            visualState.withLock { $0.lightbarRGB = flashColor }
            sendOutputAsyncUpdatingHex(spec)

            let resetDelay: DispatchTimeInterval = (weapon == .shotgun) ? .milliseconds(110) : .milliseconds(65)
            let work = DispatchWorkItem { [weak self] in
                guard let self = self else { return }
                var restore = DsOutputSpec()
                restore.update_rumble = true
                restore.audio_haptics_mode = true
                restore.motor_left = 0
                restore.motor_right = 0
                restore.update_lightbar = true
                restore.lightbar_r = baseRGB.0
                restore.lightbar_g = baseRGB.1
                restore.lightbar_b = baseRGB.2
                self.visualState.withLock { $0.lightbarRGB = baseRGB }
                self.sendOutputAsyncUpdatingHex(restore)
            }
            runtime.withLock { rt in
                rt.recoilResetWorkItem?.cancel()
                rt.recoilResetWorkItem = work
            }
            audioWorkQueue.asyncAfter(deadline: .now() + resetDelay, execute: work)

            staging.lock.lock()
            staging.ammoCount = ammo
            staging.shotsFired = shots
            staging.shotFlash = 1.0
            staging.scenarioDirty = true
            staging.lock.unlock()
            scheduleStagingFlush()
        }
    }

    private nonisolated func evaluateSupercar(
        input: DsInputState,
        risingBtns: UInt32,
        dtSec: Float,
        nowNs: UInt64
    ) {
        let gearRatios: [Float] = [3.6, 2.4, 1.75, 1.35, 1.08, 0.88]
        let throttle = Float(input.r2) / 255.0
        let brake = Float(input.l2) / 255.0

        var shifted = false
        var shiftPan: Float = 0

        runtime.lock.lock()
        var gear = runtime.carGear
        if (risingBtns & UInt32(DS_BTN_L1)) != 0 && gear > 1 {
            gear -= 1
            shifted = true
            shiftPan = -0.35
        } else if (risingBtns & UInt32(DS_BTN_R1)) != 0 && gear < 6 {
            gear += 1
            shifted = true
            shiftPan = 0.35
        }
        runtime.carGear = gear

        let ratio = gearRatios[max(0, min(gearRatios.count - 1, gear - 1))]
        var speed = runtime.carSpeedKmh
        let accel = throttle * (24.0 * ratio) - brake * 105.0 - 0.0021 * speed * speed - 2.2
        speed = max(0, min(325, speed + accel * dtSec))
        runtime.carSpeedKmh = speed

        let wheelRpm = speed * 29.0 * ratio
        let freeRev = 900.0 + throttle * 4800.0
        let targetRpm = max(freeRev, min(8600.0, 950.0 + wheelRpm))
        let rpm = runtime.carRpm + (targetRpm - runtime.carRpm) * min(1.0, dtSec * 12.0)
        runtime.carRpm = rpm

        let absActive = (brake > 0.65 && speed > 35.0)
        runtime.carAbsActive = absActive

        let rpmNorm = max(0.0, min(1.0, (rpm - 900.0) / 7700.0))
        let absToggled = (absActive != runtime.lastCarAbsSent)
        let rpmBucket = Int((rpmNorm * 8.0).rounded())
        let shouldTx = absToggled || ((nowNs &- runtime.lastSupercarTxNs) >= 48_000_000 && (rpmBucket != runtime.lastCarShiftBucket || rpm > 7800))

        if shouldTx {
            runtime.lastSupercarTxNs = nowNs
            runtime.lastCarAbsSent = absActive
            runtime.lastCarShiftBucket = rpmBucket
        }
        let absPulseDue = absActive && ((nowNs &- runtime.lastAbsPulseNs) >= 80_000_000)
        if absPulseDue {
            runtime.lastAbsPulseNs = nowNs
        }
        runtime.lock.unlock()

        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_set_engine(s, true, rpmNorm, throttle, absActive ? 1.0 : 0.0)
            if shifted {
                ds_synth_trigger_event(s, UInt8(DS_EVT_GEAR_SHIFT), 0.95, shiftPan)
            }
            if absPulseDue {
                ds_synth_trigger_event(s, UInt8(DS_EVT_ABS_PULSE), 0.85, -0.45)
            }
        }
        runtime.synthLock.unlock()

        if shouldTx || shifted {
            var spec = DsOutputSpec()
            spec.update_r2_trigger = true
            let freq = UInt8(max(14, min(70, Int(16 + rpmNorm * 48))))
            let amp = UInt8(max(1, min(6, 2 + Int(rpmNorm * 3.5))))
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 1, p1: amp, p2: freq)

            spec.update_l2_trigger = true
            if absActive {
                spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 2, p1: 7, p2: 24)
            } else {
                spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 1, p1: 8, p2: 2, p3: 7)
            }

            // F1 Shift-light RGB bar
            let rgb: (UInt8, UInt8, UInt8)
            if rpm > 7800 {
                let blinkOn = ((nowNs / 90_000_000) % 2) == 0
                rgb = blinkOn ? (255, 20, 20) : (60, 0, 0)
            } else if rpm > 5600 {
                let t = max(0, min(1, (rpm - 5600) / 2200))
                rgb = (255, UInt8(210 - t * 140), 0)
            } else {
                let t = max(0, min(1, (rpm - 900) / 4700))
                rgb = (UInt8(t * 210), 235, 45)
            }
            spec.update_lightbar = true
            spec.lightbar_r = rgb.0
            spec.lightbar_g = rgb.1
            spec.lightbar_b = rgb.2
            visualState.withLock { $0.lightbarRGB = rgb }

            if shifted {
                spec.update_rumble = true
                spec.audio_haptics_mode = false
                spec.use_rumble_v2 = true
                spec.motor_left = 150
                spec.motor_right = 190
            }
            sendOutputAsyncUpdatingHex(spec)

            if shifted {
                audioWorkQueue.asyncAfter(deadline: .now() + .milliseconds(55)) { [weak self] in
                    var clearRumble = DsOutputSpec()
                    clearRumble.update_rumble = true
                    clearRumble.audio_haptics_mode = true
                    clearRumble.use_rumble_v2 = true
                    clearRumble.motor_left = 0
                    clearRumble.motor_right = 0
                    self?.sendOutputAsyncUpdatingHex(clearRumble)
                }
            }
        }

        staging.lock.lock()
        staging.carSpeedKmh = speed
        staging.carRpm = rpm
        staging.carGear = gear
        staging.carAbsActive = absActive
        staging.scenarioDirty = true
        staging.lock.unlock()
        scheduleStagingFlush()
    }

    private nonisolated func evaluateSafecracker(input: DsInputState, risingBtns: UInt32) {
        let zone = min(9, max(0, Int((Float(input.r2) / 255.0 * 9.35).rounded())))

        runtime.lock.lock()
        let zoneChanged = (zone != runtime.prevSafeZone)
        runtime.prevSafeZone = zone
        runtime.safeCurrentZone = zone

        var unlocked = runtime.safeUnlocked
        var pinIdx = runtime.safePinIndex
        let combo = runtime.safeCombo
        let onTarget = !unlocked && pinIdx < combo.count && (zone == combo[pinIdx])
        runtime.safeOnTarget = onTarget

        var lockedPin = false
        var vaultJustOpened = false
        var nextDetentZone: Int? = nil

        let confirmPressed = (risingBtns & (UInt32(DS_BTN_CROSS) | UInt32(DS_BTN_R1))) != 0
        if confirmPressed && onTarget {
            pinIdx += 1
            runtime.safePinIndex = pinIdx
            if pinIdx >= combo.count {
                unlocked = true
                runtime.safeUnlocked = true
                runtime.safeOnTarget = false
                vaultJustOpened = true
            } else {
                lockedPin = true
                nextDetentZone = combo[pinIdx]
            }
        }
        let baseRGB = (runtime.baseLightbarR, runtime.baseLightbarG, runtime.baseLightbarB)
        runtime.lock.unlock()

        if zoneChanged && !unlocked {
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, UInt8(DS_EVT_SAFE_TUMBLER), onTarget ? 0.9 : 0.45, 0.2)
            }
            runtime.synthLock.unlock()
        }

        if vaultJustOpened {
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, UInt8(DS_EVT_SAFE_VAULT_OPEN), 1.0, 0.0)
            }
            runtime.synthLock.unlock()

            var openSpec = DsOutputSpec()
            openSpec.update_r2_trigger = true
            openSpec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            openSpec.update_l2_trigger = true
            openSpec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            openSpec.update_lightbar = true
            openSpec.lightbar_r = 255
            openSpec.lightbar_g = 200
            openSpec.lightbar_b = 30
            openSpec.update_rumble = true
            openSpec.audio_haptics_mode = false
            openSpec.use_rumble_v2 = true
            openSpec.motor_left = 180
            openSpec.motor_right = 210
            visualState.withLock { $0.lightbarRGB = (255, 200, 30) }
            sendOutputAsyncUpdatingHex(openSpec)

            audioWorkQueue.asyncAfter(deadline: .now() + .milliseconds(240)) { [weak self] in
                var stopRumble = DsOutputSpec()
                stopRumble.update_rumble = true
                stopRumble.audio_haptics_mode = true
                stopRumble.use_rumble_v2 = true
                stopRumble.motor_left = 0
                stopRumble.motor_right = 0
                self?.sendOutputAsyncUpdatingHex(stopRumble)
            }
        } else if lockedPin, let nextZone = nextDetentZone {
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_trigger_event(s, UInt8(DS_EVT_SAFE_PIN_LOCK), 0.95, 0.0)
            }
            runtime.synthLock.unlock()

            var nextSpec = DsOutputSpec()
            nextSpec.update_r2_trigger = true
            nextSpec.r2_trigger = Self.makeSafecrackerDetentSpec(targetZone: nextZone)
            nextSpec.update_lightbar = true
            nextSpec.lightbar_r = 40
            nextSpec.lightbar_g = 255
            nextSpec.lightbar_b = 120
            visualState.withLock { $0.lightbarRGB = (40, 255, 120) }
            sendOutputAsyncUpdatingHex(nextSpec)

            audioWorkQueue.asyncAfter(deadline: .now() + .milliseconds(180)) { [weak self] in
                var restore = DsOutputSpec()
                restore.update_lightbar = true
                restore.lightbar_r = baseRGB.0
                restore.lightbar_g = baseRGB.1
                restore.lightbar_b = baseRGB.2
                self?.visualState.withLock { $0.lightbarRGB = baseRGB }
                self?.sendOutputAsyncUpdatingHex(restore)
            }
        }

        staging.lock.lock()
        staging.safePinIndex = pinIdx
        staging.safeUnlocked = unlocked
        staging.safeCurrentZone = zone
        staging.safeOnTarget = runtime.withLock { $0.safeOnTarget }
        staging.scenarioDirty = true
        staging.lock.unlock()
        scheduleStagingFlush()
    }

    // MARK: - Audio DSP Render Block (Real-Time Audio / BT Thread)

    private nonisolated func renderAudioBlock(
        speaker512: UnsafeMutablePointer<Float>,
        haptic512: UnsafeMutablePointer<Float>,
        btHaptic64: UnsafeMutablePointer<Int8>
    ) {
        runtime.lock.lock()
        let source = runtime.activeAudioSource
        let tonePlaying = runtime.testTonePlaying
        let toneFreq = runtime.testToneFreq
        let tonePan = runtime.testTonePan
        var tonePhase = runtime.testTonePhase
        let filePlaying = runtime.audioFilePlaying
        let subOn = runtime.subEnabled
        let subCutoff = runtime.subCutoffHz
        let subGainVal = runtime.subGain
        let subCap = runtime.subAmpCap
        runtime.lock.unlock()

        if audioEngine.isPlayingMicClip {
            _ = audioEngine.renderRecordedClipBlock(into: speaker512)
            if subOn {
                runtime.synthLock.lock()
                if let s = runtime.synthEngine {
                    ds_synth_audio_to_haptics(s, speaker512, subCutoff, subGainVal, subCap, haptic512, btHaptic64)
                }
                runtime.synthLock.unlock()
            } else {
                haptic512.initialize(repeating: 0, count: 1024)
                btHaptic64.initialize(repeating: 0, count: 64)
            }
        } else {
            switch source {
            case .idle:
                speaker512.initialize(repeating: 0, count: 1024)
                haptic512.initialize(repeating: 0, count: 1024)
                btHaptic64.initialize(repeating: 0, count: 64)

            case .marbles:
                runtime.marbleLock.lock()
                if let m = runtime.marbleEngine {
                    ds_marbles_render_block(m, speaker512, haptic512, btHaptic64)
                } else {
                    speaker512.initialize(repeating: 0, count: 1024)
                    haptic512.initialize(repeating: 0, count: 1024)
                    btHaptic64.initialize(repeating: 0, count: 64)
                }
                runtime.marbleLock.unlock()

            case .triggerShowcase, .hapticsSynth:
                runtime.synthLock.lock()
                if let s = runtime.synthEngine {
                    ds_synth_render_block(s, speaker512, haptic512, btHaptic64)
                } else {
                    speaker512.initialize(repeating: 0, count: 1024)
                    haptic512.initialize(repeating: 0, count: 1024)
                    btHaptic64.initialize(repeating: 0, count: 64)
                }
                runtime.synthLock.unlock()

            case .audioFile:
                if filePlaying {
                    audioEngine.renderAudioFileBlock(into: speaker512)
                    if subOn {
                        runtime.synthLock.lock()
                        if let s = runtime.synthEngine {
                            ds_synth_audio_to_haptics(s, speaker512, subCutoff, subGainVal, subCap, haptic512, btHaptic64)
                        }
                        runtime.synthLock.unlock()
                    } else {
                        haptic512.initialize(repeating: 0, count: 1024)
                        btHaptic64.initialize(repeating: 0, count: 64)
                    }
                } else {
                    speaker512.initialize(repeating: 0, count: 1024)
                    haptic512.initialize(repeating: 0, count: 1024)
                    btHaptic64.initialize(repeating: 0, count: 64)
                }

            case .testTone:
                if tonePlaying {
                    let phaseInc = 2.0 * Double.pi * Double(toneFreq) / 48000.0
                    let normPan = max(-1.0, min(1.0, tonePan))
                    let gainL = Float(min(1.0, 1.0 - normPan)) * 0.28
                    let gainR = Float(min(1.0, 1.0 + normPan)) * 0.28
                    for i in 0..<512 {
                        let sample = Float(sin(tonePhase))
                        speaker512[i * 2] = sample * gainL
                        speaker512[i * 2 + 1] = sample * gainR
                        tonePhase += phaseInc
                        if tonePhase >= 2.0 * Double.pi {
                            tonePhase -= 2.0 * Double.pi
                        }
                    }
                    runtime.lock.lock()
                    runtime.testTonePhase = tonePhase
                    runtime.lock.unlock()
                } else {
                    speaker512.initialize(repeating: 0, count: 1024)
                }
                haptic512.initialize(repeating: 0, count: 1024)
                btHaptic64.initialize(repeating: 0, count: 64)
            }
        }

        // Compute live L/R Haptic & Speaker levels + throttled 64-sample oscilloscopes (<=30 Hz, avoids RT heap allocs)
        var peakSpk: Float = 0
        var peakHapL: Float = 0
        var peakHapR: Float = 0
        for i in 0..<512 {
            let spk = max(abs(speaker512[i * 2]), abs(speaker512[i * 2 + 1]))
            if spk > peakSpk { peakSpk = spk }
            let hl = abs(haptic512[i * 2])
            let hr = abs(haptic512[i * 2 + 1])
            if hl > peakHapL { peakHapL = hl }
            if hr > peakHapR { peakHapR = hr }
        }

        let nowNs = DispatchTime.now().uptimeNanoseconds
        staging.lock.lock()
        staging.speakerLevel = staging.speakerLevel * 0.5 + min(1.0, peakSpk * 1.4) * 0.5
        staging.hapticLevelL = staging.hapticLevelL * 0.5 + min(1.0, peakHapL * 1.3) * 0.5
        staging.hapticLevelR = staging.hapticLevelR * 0.5 + min(1.0, peakHapR * 1.3) * 0.5
        if nowNs &- staging.lastAudioScopeNs >= 35_000_000 {
            staging.lastAudioScopeNs = nowNs
            if staging.hapticScopeL.count == 64 && staging.hapticScopeR.count == 64 {
                for i in 0..<64 {
                    let idx = i * 8
                    staging.hapticScopeL[i] = haptic512[idx * 2]
                    staging.hapticScopeR[i] = haptic512[idx * 2 + 1]
                }
            }
        }
        staging.hasNewAudioLevels = true
        staging.lock.unlock()
        scheduleStagingFlush()
    }

    // MARK: - Throttled ~25 Hz Telemetry Flush to MainActor (keeps 120 FPS VisualState & BT Audio contention-free)

    private nonisolated func scheduleStagingFlush() {
        staging.lock.lock()
        if staging.flushScheduled {
            staging.lock.unlock()
            return
        }
        staging.flushScheduled = true
        staging.lock.unlock()

        Task { @MainActor [weak self] in
            self?.flushStagingToMain()
        }
    }

    private func flushStagingToMain() {
        let nowNs = DispatchTime.now().uptimeNanoseconds

        staging.lock.lock()
        let elapsedNs = nowNs &- staging.lastFlushNs
        if elapsedNs < 40_000_000 && !staging.toggleMicMuteRequested && !staging.scenarioDirty {
            staging.lock.unlock()
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(40)) { [weak self] in
                self?.flushStagingToMain()
            }
            return
        }

        staging.flushScheduled = false
        staging.lastFlushNs = nowNs

        let hasHid = staging.hasNewHidState
        staging.hasNewHidState = false
        let input = staging.input
        let imu = staging.imu
        let marbles = staging.marbles
        let stats = staging.stats
        let rawIn = staging.lastRawInput
        let prevIn = staging.prevRawInput

        let hasOutHex = staging.hasNewOutputHex
        staging.hasNewOutputHex = false
        let rawOut = staging.lastRawOutput

        let hasAudio = staging.hasNewAudioLevels
        staging.hasNewAudioLevels = false
        let spkLvl = staging.speakerLevel
        let hapL = staging.hapticLevelL
        let hapR = staging.hapticLevelR
        let scL = staging.hapticScopeL
        let scR = staging.hapticScopeR

        let hasMic = staging.hasNewMicMetrics
        staging.hasNewMicMetrics = false
        let micLvl = staging.micLevel
        let micSc = staging.micScope

        let keepAlive = staging.keepAlivePings
        let btAudioPkts = staging.btAudioPacketsSent
        let btLatency = staging.btWriteLatencyMs
        let btMicPkts = staging.btMicPacketsReceived

        let scenarioChanged = staging.scenarioDirty
        staging.scenarioDirty = false
        let sAmmo = staging.ammoCount
        let sShots = staging.shotsFired
        let sFlash = staging.shotFlash
        let sSpeed = staging.carSpeedKmh
        let sRpm = staging.carRpm
        let sGear = staging.carGear
        let sAbs = staging.carAbsActive
        let sPin = staging.safePinIndex
        let sUnlocked = staging.safeUnlocked
        let sZone = staging.safeCurrentZone
        let sOnTarget = staging.safeOnTarget

        let muteToggle = staging.toggleMicMuteRequested
        staging.toggleMicMuteRequested = false
        staging.lock.unlock()

        if hasHid {
            telemetry.input = input
            telemetry.imu = imu
            telemetry.marbles = marbles
            telemetry.pollRateHz = stats.pollRateHz
            telemetry.rttMs = stats.rttMs
            telemetry.crcOkCount = stats.crcOkCount
            telemetry.crcFailCount = stats.crcFailCount
            telemetry.droppedSeqCount = stats.droppedSeqCount
            telemetry.lastRawInput = rawIn
            telemetry.prevRawInput = prevIn
        }
        if hasOutHex {
            telemetry.lastRawOutput = rawOut
        }
        if hasAudio {
            telemetry.speakerLevel = spkLvl
            telemetry.hapticLevelL = hapL
            telemetry.hapticLevelR = hapR
            telemetry.hapticScopeL = scL
            telemetry.hapticScopeR = scR
        }
        if hasMic {
            telemetry.micLevel = micLvl
            telemetry.micScope = micSc
        }

        telemetry.keepAlivePings = keepAlive
        telemetry.btAudioPacketsSent = btAudioPkts
        telemetry.btWriteLatencyMs = btLatency
        telemetry.btMicPacketsReceived = btMicPkts

        if scenarioChanged {
            ammoCount = sAmmo
            shotsFired = sShots
            lastShotFlash = sFlash
            carSpeedKmh = sSpeed
            carRpm = sRpm
            carGear = sGear
            carAbsActive = sAbs
            safePinIndex = sPin
            safeUnlocked = sUnlocked
            safeCurrentZone = sZone
            safeOnTarget = sOnTarget
        }

        if muteToggle {
            syncMicMuteFromButton()
        }
    }

    // MARK: - 60 Hz UI Animation, Flash Decay & Disconnected Marble Stepper

    private func startUiAnimationTimer() {
        uiAnimationTimer?.invalidate()
        let timer = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tickUiAnimation()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        uiAnimationTimer = timer
    }

    private func tickUiAnimation() {
        // Smoothly decay Armory shot flash
        if lastShotFlash > 0.005 {
            lastShotFlash = max(0, lastShotFlash - 0.09)
            runtime.withLock { $0.shotFlash = lastShotFlash }
        }

        // Step marbles physics cleanly even when no physical controller is connected
        let marblesVisibleOffline = showMarbleChamber || (selectedTab == .games && selectedGame == .marbles)
        if !telemetry.connected && marblesVisibleOffline {
            var snap = DsMarbleSnapshot()
            runtime.marbleLock.lock()
            if let m = runtime.marbleEngine {
                ds_marbles_step(m, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0 / 60.0)
                ds_marbles_get_snapshot(m, &snap)
            }
            runtime.marbleLock.unlock()
            visualState.withLock { $0.marbles = snap }
            offlineMarbleUiTick &+= 1
            if (offlineMarbleUiTick % 3) == 0 {
                telemetry.marbles = snap
            }
        }

        // Dynamic Lightbar Animations (Rainbow, Breathing, Trigger Reactive, Audio Reactive)
        guard lightbarAnim != "Static" else { return }
        guard !(selectedTab == .triggerScenarios && activeScenario == .supercar) else { return }
        guard selectedTab != .games else { return }

        let now = Date.timeIntervalSinceReferenceDate
        let rgb: (UInt8, UInt8, UInt8)
        switch lightbarAnim {
        case "Rainbow":
            let hue = (now * 0.22).truncatingRemainder(dividingBy: 1.0)
            let c = NSColor(calibratedHue: CGFloat(hue), saturation: 1.0, brightness: 1.0, alpha: 1.0)
            rgb = (
                UInt8(max(0, min(255, c.redComponent * 255))),
                UInt8(max(0, min(255, c.greenComponent * 255))),
                UInt8(max(0, min(255, c.blueComponent * 255)))
            )
        case "Breathing":
            let wave = 0.12 + 0.88 * (0.5 + 0.5 * sin(now * 2.4))
            rgb = (
                UInt8(max(0, min(255, lightbarR * wave))),
                UInt8(max(0, min(255, lightbarG * wave))),
                UInt8(max(0, min(255, lightbarB * wave)))
            )
        case "Trigger Reactive":
            let l = Double(telemetry.input.l2) / 255.0
            let r = Double(telemetry.input.r2) / 255.0
            rgb = (
                UInt8(max(0, min(255, 255.0 * r))),
                UInt8(max(0, min(255, 80.0 + 170.0 * (1.0 - max(l, r))))),
                UInt8(max(0, min(255, 255.0 * l)))
            )
        case "Audio Reactive":
            let lvl = Double(max(telemetry.speakerLevel, max(telemetry.hapticLevelL, telemetry.hapticLevelR)))
            let boost = min(1.0, 0.15 + lvl * 1.4)
            rgb = (
                UInt8(max(0, min(255, 255.0 * lvl))),
                UInt8(max(0, min(255, 190.0 * boost))),
                UInt8(max(0, min(255, 255.0 * (1.0 - lvl * 0.4) * boost)))
            )
        default:
            return
        }

        visualState.withLock { $0.lightbarRGB = rgb }
        if telemetry.connected && (now - lastDynamicLightbarTxTime) >= (1.0 / 20.0) {
            lastDynamicLightbarTxTime = now
            var spec = DsOutputSpec()
            spec.update_lightbar = true
            spec.lightbar_r = rgb.0
            spec.lightbar_g = rgb.1
            spec.lightbar_b = rgb.2
            sendOutputAsyncUpdatingHex(spec)
        }
    }

    // MARK: - 3D Showcase & Marbles Actions

    public func applyMarbleConfig() {
        let cnt = UInt32(max(1, min(Int(DS_MAX_MARBLES), marbleCount)))
        let mat = marbleMaterial.rawValue
        let bounce = marbleBounciness
        let fric = marbleFriction
        let hGain = marbleHapticGain
        let sGain = marbleSpeakerGain

        runtime.marbleLock.lock()
        if let m = runtime.marbleEngine {
            ds_marbles_configure(m, cnt, mat, bounce, fric, hGain, sGain)
        }
        runtime.marbleLock.unlock()
    }

    public func shakeMarbles() {
        let ix = Float.random(in: -3.2...3.2)
        let iy = Float.random(in: 2.2...4.5)
        var snap = DsMarbleSnapshot()
        runtime.marbleLock.lock()
        if let m = runtime.marbleEngine {
            ds_marbles_shake_impulse(m, ix, iy)
            ds_marbles_get_snapshot(m, &snap)
        }
        runtime.marbleLock.unlock()
        visualState.withLock { $0.marbles = snap }
        telemetry.marbles = snap
    }

    public func recenterIMU() {
        runtime.imuLock.lock()
        if let f = runtime.imuFilter {
            ds_imu_reset_orientation(f)
        }
        runtime.imuLock.unlock()
    }

    public func startGyroDriftCalibration() {
        runtime.imuLock.lock()
        if let f = runtime.imuFilter {
            ds_imu_start_drift_calibration(f)
        }
        runtime.imuLock.unlock()
    }

    public func clearTouchpadCanvas() {
        visualState.withLock { vs in
            vs.touchTrails.removeAll()
            vs.activeStroke0.removeAll()
            vs.activeStroke1.removeAll()
            vs.touchDirtyVersion &+= 1
        }
    }

    // MARK: - Trigger Scenarios Actions

    public func activateScenario(_ scenario: TriggerScenario) {
        activeScenario = scenario
        activeAudioSource = .triggerShowcase

        runtime.withLock { rt in
            rt.activeScenario = scenario
        }

        switch scenario {
        case .armory:
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_set_engine(s, false, 0, 0, 0)
                ds_synth_set_mode(s, UInt8(DS_SYNTH_SILENT), 0, 0, 0, 1.0, 1.0)
            }
            runtime.synthLock.unlock()
            selectWeapon(selectedWeapon)

        case .supercar:
            runtime.withLock { rt in
                rt.lastSupercarTxNs = 0
                rt.lastCarAbsSent = false
                rt.lastCarShiftBucket = -1
            }
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_set_mode(s, UInt8(DS_SYNTH_SILENT), 0, 0, 0, 1.0, 1.0)
                ds_synth_set_engine(s, true, 0.05, 0, 0)
            }
            runtime.synthLock.unlock()

            var spec = DsOutputSpec()
            spec.update_l2_trigger = true
            spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 1, p1: 8, p2: 2, p3: 7)
            spec.update_r2_trigger = true
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_VIBRATION), p0: 1, p1: 2, p2: 18)
            spec.update_rumble = true
            spec.audio_haptics_mode = true
            spec.update_motor_power = true
            spec.trigger_power_reduction = UInt8(triggerPowerReduction)
            spec.haptic_power_reduction = UInt8(hapticPowerReduction)
            spec.haptic_low_pass_filter = hapticLPF
            sendOutputSyncUpdatingHex(spec)

        case .safecracker:
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_set_engine(s, false, 0, 0, 0)
                ds_synth_set_mode(s, UInt8(DS_SYNTH_SILENT), 0, 0, 0, 1.0, 1.0)
            }
            runtime.synthLock.unlock()
            applySafecrackerTriggerForCurrentPin()
        }
    }

    public func selectWeapon(_ weapon: ArmoryWeapon) {
        selectedWeapon = weapon
        let mag = Self.magazineSize(for: weapon)
        ammoCount = mag
        shotsFired = 0
        lastShotFlash = 0

        runtime.withLock { rt in
            rt.selectedWeapon = weapon
            rt.ammoCount = mag
            rt.shotsFired = 0
            rt.shotFlash = 0
            rt.armoryShotFiredThisPull = false
            rt.bowArmed = false
        }

        applyWeaponTriggers(weapon: weapon)
    }

    public func reloadWeapon() {
        let mag = Self.magazineSize(for: selectedWeapon)
        ammoCount = mag
        runtime.withLock { rt in
            rt.ammoCount = mag
            rt.armoryShotFiredThisPull = false
            rt.bowArmed = false
        }
        applyWeaponTriggers(weapon: selectedWeapon)
        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_trigger_event(s, UInt8(DS_EVT_SAFE_PIN_LOCK), 0.7, 0.0)
        }
        runtime.synthLock.unlock()
    }

    private func applyWeaponTriggers(weapon: ArmoryWeapon) {
        var spec = DsOutputSpec()
        spec.update_l2_trigger = true
        spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 2, p1: 8, p2: 2, p3: 5)
        spec.update_r2_trigger = true

        switch weapon {
        case .pistol:
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_WEAPON), p0: 3, p1: 6, p2: 7)
        case .shotgun:
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_WEAPON), p0: 2, p1: 7, p2: 8)
        case .smg:
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_MACHINE), p0: 2, p1: 8, p2: 6, p3: 2, p4: 18, p5: 1)
        case .bow:
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_BOW), p0: 1, p1: 8, p2: 7, p3: 6)
        }

        spec.update_rumble = true
        spec.audio_haptics_mode = true
        spec.update_motor_power = true
        spec.trigger_power_reduction = UInt8(triggerPowerReduction)
        spec.haptic_power_reduction = UInt8(hapticPowerReduction)
        spec.haptic_low_pass_filter = hapticLPF
        sendOutputSyncUpdatingHex(spec)
    }

    public func resetSafecracker() {
        let newCombo = [
            Int.random(in: 2...8),
            Int.random(in: 2...8),
            Int.random(in: 2...8)
        ]
        safeCombo = newCombo
        safePinIndex = 0
        safeUnlocked = false
        safeOnTarget = false

        runtime.withLock { rt in
            rt.safeCombo = newCombo
            rt.safePinIndex = 0
            rt.safeUnlocked = false
            rt.safeOnTarget = false
            rt.prevSafeZone = -1
        }
        applySafecrackerTriggerForCurrentPin()
        applyLighting()
    }

    private func applySafecrackerTriggerForCurrentPin() {
        let targetZone = safePinIndex < safeCombo.count ? safeCombo[safePinIndex] : 5
        var spec = DsOutputSpec()
        spec.update_l2_trigger = true
        spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        spec.update_r2_trigger = true
        spec.r2_trigger = safeUnlocked
            ? Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            : Self.makeSafecrackerDetentSpec(targetZone: targetZone)
        spec.update_rumble = true
        spec.audio_haptics_mode = true
        sendOutputSyncUpdatingHex(spec)
    }

    private func stopScenarioEffects(restoreTriggers: Bool) {
        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_set_engine(s, false, 0, 0, 0)
        }
        runtime.synthLock.unlock()

        if restoreTriggers && hidBridge.isConnected {
            var spec = DsOutputSpec()
            spec.update_r2_trigger = true
            spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            spec.update_l2_trigger = true
            spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
            spec.update_rumble = true
            spec.audio_haptics_mode = true
            spec.update_lightbar = true
            spec.lightbar_r = UInt8(max(0, min(255, lightbarR)))
            spec.lightbar_g = UInt8(max(0, min(255, lightbarG)))
            spec.lightbar_b = UInt8(max(0, min(255, lightbarB)))
            visualState.withLock { $0.lightbarRGB = (spec.lightbar_r, spec.lightbar_g, spec.lightbar_b) }
            sendOutputAsyncUpdatingHex(spec)
        }
    }

    private static func magazineSize(for weapon: ArmoryWeapon) -> Int {
        switch weapon {
        case .pistol: return 12
        case .shotgun: return 6
        case .smg: return 30
        case .bow: return 8
        }
    }

    // MARK: - Trigger Lab (All 13 Modes)

    public func applyTriggerLab() {
        runtime.withLock { $0.triggerPowerReduction = UInt8(triggerPowerReduction) }

        var spec = DsOutputSpec()
        spec.update_r2_trigger = true
        spec.r2_trigger = r2Spec
        spec.update_l2_trigger = true
        spec.l2_trigger = mirrorTriggers ? r2Spec : l2Spec
        spec.update_motor_power = true
        spec.trigger_power_reduction = UInt8(triggerPowerReduction)
        spec.haptic_power_reduction = UInt8(hapticPowerReduction)
        spec.haptic_low_pass_filter = hapticLPF
        sendOutputSyncUpdatingHex(spec)
    }

    public func resetTriggersOff() {
        let off = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        r2Spec = off
        l2Spec = off
        applyTriggerLab()
    }

    public func applyTriggerPreset(_ name: String) {
        let presetSpec: DsTriggerSpec
        switch name {
        case "Off":
            resetTriggersOff()
            return
        case "Pistol":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_WEAPON), p0: 3, p1: 6, p2: 7)
        case "Shotgun":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_WEAPON), p0: 2, p1: 7, p2: 8)
        case "Bow":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_BOW), p0: 1, p1: 8, p2: 7, p3: 6)
        case "Machine Gun":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_MACHINE), p0: 2, p1: 8, p2: 6, p3: 2, p4: 18, p5: 1)
        case "Gas Pedal":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 1, p1: 9, p2: 1, p3: 5)
        case "Brake Pedal":
            let brake = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_SLOPE_FEEDBACK), p0: 1, p1: 8, p2: 2, p3: 8)
            l2Spec = brake
            if mirrorTriggers { r2Spec = brake }
            applyTriggerLab()
            return
        case "Sticky Mud":
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_GALLOPING), p0: 1, p1: 8, p2: 2, p3: 5, p4: 10)
        case "Wave Detents":
            presetSpec = Self.makeTriggerSpec(
                mode: UInt8(DS_TRIG_MULTI_FEEDBACK),
                zones: [2, 6, 2, 7, 2, 7, 2, 8, 3, 6]
            )
        default:
            presetSpec = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        }

        r2Spec = presetSpec
        if mirrorTriggers {
            l2Spec = presetSpec
        }
        applyTriggerLab()
    }

    // MARK: - Haptics & Rumble Lab

    public func applyRumble() {
        rumblePulseWorkItem?.cancel()
        let left = UInt8(max(0, min(255, Int(rumbleLeft.rounded()))))
        let right = UInt8(max(0, min(255, Int(rumbleRight.rounded()))))
        let rumbleNonZero = (left > 0 || right > 0)

        runtime.withLock { rt in
            rt.hapticPowerReduction = UInt8(hapticPowerReduction)
            rt.hapticLPF = hapticLPF
        }

        var spec = DsOutputSpec()
        spec.update_rumble = true
        spec.use_rumble_v2 = useRumbleV2
        // When stopping active rumble, send explicit 0 motors with HAPTICS_SELECT first so motors halt cleanly
        if rumbleNonZero || prevRumbleWasActive {
            spec.audio_haptics_mode = false
            spec.motor_left = left
            spec.motor_right = right
        } else {
            spec.audio_haptics_mode = true
        }
        prevRumbleWasActive = rumbleNonZero

        spec.update_motor_power = true
        spec.trigger_power_reduction = UInt8(triggerPowerReduction)
        spec.haptic_power_reduction = UInt8(hapticPowerReduction)
        spec.haptic_low_pass_filter = hapticLPF
        sendOutputSyncUpdatingHex(spec)
    }

    public func pulseRumble(left: UInt8, right: UInt8, durationMs: Int = 250) {
        rumblePulseWorkItem?.cancel()
        rumbleLeft = Double(left)
        rumbleRight = Double(right)
        applyRumble()

        let work = DispatchWorkItem { [weak self] in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.rumbleLeft = 0
                self.rumbleRight = 0
                self.applyRumble()
            }
        }
        rumblePulseWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(max(20, durationMs)), execute: work)
    }

    public func applySynthConfig() {
        let mode = synthMode
        let p1 = synthParam1
        let p2 = synthParam2
        let p3 = synthParam3
        let gL = synthGainL
        let gR = synthGainR

        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_set_engine(s, false, 0, 0, 0)
            ds_synth_set_mode(s, mode, p1, p2, p3, gL, gR)
        }
        runtime.synthLock.unlock()

        // Ensure HD VCM audio haptics are enabled on the controller
        if hidBridge.isConnected && rumbleLeft == 0 && rumbleRight == 0 {
            var spec = DsOutputSpec()
            spec.update_rumble = true
            spec.audio_haptics_mode = true
            sendOutputAsyncUpdatingHex(spec)
        }
    }

    public func triggerOneShotHaptic(_ eventId: UInt8, pan: Float = 0) {
        if activeAudioSource != .hapticsSynth && activeAudioSource != .triggerShowcase {
            synthMode = UInt8(DS_SYNTH_SILENT)
            activeAudioSource = .hapticsSynth
            applySynthConfig()
        }
        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_trigger_event(s, eventId, 1.0, pan)
        }
        runtime.synthLock.unlock()
    }

    // MARK: - Audio & Mic Lab

    public func applyAudioSettings() {
        let outputPath: UInt8
        switch audioOutputMode {
        case 1: outputPath = 0 // HeadphonesStereo
        case 2: outputPath = 2 // HeadphonesAndSpeaker
        default: outputPath = 3 // SpeakerOnly
        }

        let spkVolByte: UInt8
        if speakerVolume <= 0.5 {
            spkVolByte = 0
        } else {
            // Map 1...100 smoothly into DualSense safe PS5 amplifier range 0x3D...0x64 (61...100)
            spkVolByte = UInt8(min(0x64, max(0x3D, Int((61.0 + (speakerVolume / 100.0) * 39.0).rounded()))))
        }

        let hpVolByte = UInt8(max(0, min(127, Int(headphoneVolume.rounded()))))
        let micVolByte = UInt8(max(0, min(64, Int(micVolume.rounded()))))
        let desiredMuteLed: UInt8 = micMuted ? 1 : 0
        if muteLedMode != desiredMuteLed {
            muteLedMode = desiredMuteLed
        }
        visualState.withLock { $0.muteLedMode = muteLedMode }

        let speakerEnabled = (audioOutputMode == 1)
            ? (hpVolByte > 0)
            : (spkVolByte > 0 || (audioOutputMode == 2 && hpVolByte > 0))
        audioEngine.updateAudioRouting(
            outputMode: audioOutputMode,
            headphonePlugged: telemetry.input.headphone_plugged,
            speakerEnabled: speakerEnabled,
            btMicDuplex: btMicDuplexEnabled
        )

        var spec = DsOutputSpec()
        spec.update_audio_control = true
        spec.mic_select = UInt8(max(0, min(2, micSelect)))
        spec.echo_cancellation = echoCancellation
        spec.noise_cancellation = noiseCancellation
        spec.output_path = outputPath
        spec.input_path = 0

        spec.update_audio_control2 = true
        spec.speaker_preamp_gain = UInt8(max(0, min(7, speakerPreampGain)))
        spec.beamforming = beamforming

        spec.update_headphone_vol = true
        spec.headphone_volume = hpVolByte
        spec.update_speaker_vol = true
        spec.speaker_volume = spkVolByte
        spec.update_mic_vol = true
        spec.mic_volume = micVolByte

        spec.update_mute_led = true
        spec.mute_led = muteLedMode

        spec.update_power_save = true
        spec.power_save_flags = buildPowerSaveFlags()

        sendOutputSyncUpdatingHex(spec)

        if Int32(hidBridge.currentTransport) == DS_TRANSPORT_BLUETOOTH {
            hidBridge.sendBtAudioControlPacket(micEnabled: btMicDuplexEnabled && !micMuted)
        }
    }

    public func toggleTestTone() {
        if testTonePlaying {
            testTonePlaying = false
            if activeAudioSource == .testTone {
                activeAudioSource = .idle
            }
        } else {
            audioFilePlaying = false
            audioEngine.stopRecordedClip()
            isPlayingMicClip = false
            testTonePlaying = true
            activeAudioSource = .testTone
        }
        syncAudioConfigSnapshot()
    }

    public func loadAudioFile(url: URL) {
        do {
            let name = try audioEngine.loadAudioFile(url: url)
            loadedAudioFileName = name
            testTonePlaying = false
            audioFilePlaying = true
            activeAudioSource = .audioFile
            syncAudioConfigSnapshot()
        } catch {
            loadedAudioFileName = "Load error: \(error.localizedDescription)"
            audioFilePlaying = false
            syncAudioConfigSnapshot()
        }
    }

    public func toggleAudioFilePlayback() {
        guard loadedAudioFileName != nil else { return }
        if audioFilePlaying {
            audioFilePlaying = false
            if activeAudioSource == .audioFile {
                activeAudioSource = .idle
            }
        } else {
            testTonePlaying = false
            audioEngine.stopRecordedClip()
            isPlayingMicClip = false
            audioFilePlaying = true
            activeAudioSource = .audioFile
        }
        syncAudioConfigSnapshot()
    }

    public func toggleMicRecording() {
        if isRecordingMic {
            hasRecordedClip = audioEngine.stopMicRecording()
            isRecordingMic = false
        } else {
            isPlayingMicClip = false
            audioEngine.startMicRecording()
            isRecordingMic = true
        }
    }

    public func playRecordedMicClip() {
        if isRecordingMic {
            hasRecordedClip = audioEngine.stopMicRecording()
            isRecordingMic = false
        }
        if audioEngine.playRecordedClip() {
            testTonePlaying = false
            audioFilePlaying = false
            isPlayingMicClip = true
            syncAudioConfigSnapshot()
        }
    }

    public func syncMicMuteFromButton() {
        micMuted.toggle()
        muteLedMode = micMuted ? 1 : 0
        applyAudioSettings()
    }

    private func syncAudioConfigSnapshot() {
        let src = activeAudioSource
        let toneOn = testTonePlaying
        let toneF = testToneFreq
        let toneP = testTonePan
        let fileOn = audioFilePlaying
        let subOn = subEnabled
        let cutoff = subCutoffHz
        let gain = subGain
        let cap = UInt8(max(0, min(127, subAmpCap)))

        runtime.withLock { rt in
            rt.activeAudioSource = src
            rt.testTonePlaying = toneOn
            rt.testToneFreq = toneF
            rt.testTonePan = toneP
            rt.audioFilePlaying = fileOn
            rt.subEnabled = subOn
            rt.subCutoffHz = cutoff
            rt.subGain = gain
            rt.subAmpCap = cap
        }
        audioEngine.btStreamKeepWarm = (src != .idle) || isPlayingMicClip
    }

    // MARK: - Games Arcade Hardware Helpers

    public func enterGameAudioMode(useMarbles: Bool) {
        if useMarbles {
            activeAudioSource = .marbles
            applyMarbleConfig()
        } else {
            activeAudioSource = .triggerShowcase
            runtime.synthLock.lock()
            if let s = runtime.synthEngine {
                ds_synth_set_engine(s, false, 0, 0, 0)
                ds_synth_set_mode(s, UInt8(DS_SYNTH_SILENT), 0, 0, 0, 1.0, 1.0)
            }
            runtime.synthLock.unlock()
        }

        if hidBridge.isConnected {
            var spec = DsOutputSpec()
            spec.update_rumble = true
            spec.audio_haptics_mode = true
            spec.update_motor_power = true
            spec.trigger_power_reduction = UInt8(triggerPowerReduction)
            spec.haptic_power_reduction = UInt8(hapticPowerReduction)
            spec.haptic_low_pass_filter = hapticLPF
            sendOutputAsyncUpdatingHex(spec)
        }
    }

    public func setGameTriggers(l2: DsTriggerSpec, r2: DsTriggerSpec) {
        var l2Copy = l2
        var r2Copy = r2
        var l2Bytes = [UInt8](repeating: 0, count: 11)
        var r2Bytes = [UInt8](repeating: 0, count: 11)
        ds_encode_trigger(&l2Copy, &l2Bytes)
        ds_encode_trigger(&r2Copy, &r2Bytes)

        let l2Changed = (lastGameL2Encoded != l2Bytes)
        let r2Changed = (lastGameR2Encoded != r2Bytes)
        guard l2Changed || r2Changed else { return }

        lastGameL2Encoded = l2Bytes
        lastGameR2Encoded = r2Bytes

        guard hidBridge.isConnected else { return }
        var spec = DsOutputSpec()
        if l2Changed {
            spec.update_l2_trigger = true
            spec.l2_trigger = l2
        }
        if r2Changed {
            spec.update_r2_trigger = true
            spec.r2_trigger = r2
        }
        sendOutputAsyncUpdatingHex(spec)
    }

    public func setGameLightbar(r: UInt8, g: UInt8, b: UInt8) {
        visualState.withLock { $0.lightbarRGB = (r, g, b) }

        if let prev = lastGameLightbarRGB, prev.0 == r && prev.1 == g && prev.2 == b {
            return
        }
        let now = Date.timeIntervalSinceReferenceDate
        // Rate-limit rapid game RGB sweeps to <=20 Hz so 0x31 packets never contend with 0x39 BT audio
        if (now - lastGameLightbarTxTime) < 0.05 {
            return
        }
        lastGameLightbarRGB = (r, g, b)
        lastGameLightbarTxTime = now

        guard hidBridge.isConnected else { return }
        var spec = DsOutputSpec()
        spec.update_lightbar = true
        spec.lightbar_r = r
        spec.lightbar_g = g
        spec.lightbar_b = b
        sendOutputAsyncUpdatingHex(spec)
    }

    public func setGamePlayerLeds(_ mask: UInt8) {
        let clamped = mask & 0x1F
        visualState.withLock { $0.playerLeds = clamped }
        guard lastGamePlayerLedsMask != clamped else { return }
        lastGamePlayerLedsMask = clamped

        guard hidBridge.isConnected else { return }
        var spec = DsOutputSpec()
        spec.update_player_leds = true
        spec.player_leds = clamped | 0x20
        spec.led_brightness = min(2, ledBrightness)
        sendOutputAsyncUpdatingHex(spec)
    }

    public func playGameSfx(_ eventId: UInt8, intensity: Float = 1.0, pan: Float = 0.0) {
        let clampedIntensity = max(0.0, min(1.5, intensity))
        let clampedPan = max(-1.0, min(1.0, pan))
        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_trigger_event(s, eventId, clampedIntensity, clampedPan)
        }
        runtime.synthLock.unlock()
    }

    public func pulseGameRumble(left: UInt8, right: UInt8, durationMs: Int = 70) {
        gameRumbleResetWorkItem?.cancel()
        guard hidBridge.isConnected else { return }

        var spec = DsOutputSpec()
        spec.update_rumble = true
        spec.audio_haptics_mode = false
        spec.use_rumble_v2 = true
        spec.motor_left = left
        spec.motor_right = right
        sendOutputAsyncUpdatingHex(spec)

        let clampedMs = max(20, min(500, durationMs))
        let work = DispatchWorkItem { [weak self] in
            guard let self = self else { return }
            var restore = DsOutputSpec()
            restore.update_rumble = true
            restore.audio_haptics_mode = true
            restore.use_rumble_v2 = true
            restore.motor_left = 0
            restore.motor_right = 0
            self.sendOutputAsyncUpdatingHex(restore)
        }
        gameRumbleResetWorkItem = work
        audioWorkQueue.asyncAfter(deadline: .now() + .milliseconds(clampedMs), execute: work)
    }

    public func resetGameHardware() {
        gameRumbleResetWorkItem?.cancel()
        gameRumbleResetWorkItem = nil
        lastGameL2Encoded = nil
        lastGameR2Encoded = nil
        lastGameLightbarRGB = nil
        lastGameLightbarTxTime = 0
        lastGamePlayerLedsMask = nil

        runtime.synthLock.lock()
        if let s = runtime.synthEngine {
            ds_synth_set_engine(s, false, 0, 0, 0)
            ds_synth_set_mode(s, UInt8(DS_SYNTH_SILENT), 0, 0, 0, 1.0, 1.0)
        }
        runtime.synthLock.unlock()

        let r = UInt8(max(0, min(255, Int(lightbarR.rounded()))))
        let g = UInt8(max(0, min(255, Int(lightbarG.rounded()))))
        let b = UInt8(max(0, min(255, Int(lightbarB.rounded()))))
        let leds = playerLedsMask & 0x1F
        visualState.withLock { vs in
            vs.lightbarRGB = (r, g, b)
            vs.playerLeds = leds
        }

        guard hidBridge.isConnected else { return }
        var spec = DsOutputSpec()
        spec.update_rumble = true
        spec.audio_haptics_mode = true
        spec.motor_left = 0
        spec.motor_right = 0
        spec.update_l2_trigger = true
        spec.l2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        spec.update_r2_trigger = true
        spec.r2_trigger = Self.makeTriggerSpec(mode: UInt8(DS_TRIG_OFF))
        spec.update_lightbar = true
        spec.lightbar_r = r
        spec.lightbar_g = g
        spec.lightbar_b = b
        spec.update_player_leds = true
        spec.player_leds = leds | (playerLedsInstant ? 0x20 : 0x00)
        spec.led_brightness = min(2, ledBrightness)
        sendOutputAsyncUpdatingHex(spec)
    }

    // MARK: - Lighting Lab

    public func applyLighting() {
        let r = UInt8(max(0, min(255, Int(lightbarR.rounded()))))
        let g = UInt8(max(0, min(255, Int(lightbarG.rounded()))))
        let b = UInt8(max(0, min(255, Int(lightbarB.rounded()))))
        let mask = (playerLedsMask & 0x1F) | (playerLedsInstant ? 0x20 : 0x00)
        let bright = min(2, ledBrightness)
        let muteLed = min(2, muteLedMode)

        runtime.withLock { rt in
            rt.baseLightbarR = r
            rt.baseLightbarG = g
            rt.baseLightbarB = b
        }

        visualState.withLock { vs in
            vs.lightbarRGB = (r, g, b)
            vs.playerLeds = playerLedsMask & 0x1F
            vs.muteLedMode = muteLed
        }

        var spec = DsOutputSpec()
        spec.update_lightbar = true
        spec.lightbar_r = r
        spec.lightbar_g = g
        spec.lightbar_b = b
        spec.update_player_leds = true
        spec.player_leds = mask
        spec.led_brightness = bright
        spec.update_mute_led = true
        spec.mute_led = muteLed
        sendOutputSyncUpdatingHex(spec)
    }

    public func setLightbarRGB(_ r: UInt8, _ g: UInt8, _ b: UInt8) {
        // Guard against 1-LSB sRGB truncation roundtrips from SwiftUI ColorPicker.onChange
        if let ns = NSColor(lightbarColor).usingColorSpace(.sRGB) {
            let curR = ns.redComponent * 255.0
            let curG = ns.greenComponent * 255.0
            let curB = ns.blueComponent * 255.0
            let pickerDiffers = abs(curR - Double(r)) > 1.5 || abs(curG - Double(g)) > 1.5 || abs(curB - Double(b)) > 1.5
            if !pickerDiffers && Date() < suppressColorPickerSyncUntil {
                return
            }
            if pickerDiffers {
                suppressColorPickerSyncUntil = Date().addingTimeInterval(0.15)
                lightbarColor = Color(red: Double(r) / 255.0, green: Double(g) / 255.0, blue: Double(b) / 255.0)
            }
        } else {
            suppressColorPickerSyncUntil = Date().addingTimeInterval(0.15)
            lightbarColor = Color(red: Double(r) / 255.0, green: Double(g) / 255.0, blue: Double(b) / 255.0)
        }

        lightbarR = Double(r)
        lightbarG = Double(g)
        lightbarB = Double(b)
        applyLighting()
    }

    public func sendLightbarFadeOut() {
        var spec = DsOutputSpec()
        spec.update_lightbar_setup = true
        spec.lightbar_setup = 0x02
        sendOutputSyncUpdatingHex(spec)
    }

    public func releaseLedsToFirmware() {
        var spec = DsOutputSpec()
        spec.release_leds = true
        sendOutputSyncUpdatingHex(spec)
    }

    // MARK: - Hardware & RE Lab

    public func applyPowerSave() {
        var spec = DsOutputSpec()
        spec.update_power_save = true
        spec.power_save_flags = buildPowerSaveFlags()
        sendOutputSyncUpdatingHex(spec)
    }

    public func refreshFeatureReports() {
        hidBridge.refreshFeatureReports()
    }

    public func sendManualKeepAlivePing() {
        hidBridge.sendManualKeepAlivePing()
    }

    public func powerOffController() {
        gameRumbleResetWorkItem?.cancel()
        rumblePulseWorkItem?.cancel()
        testTonePlaying = false
        audioFilePlaying = false
        audioEngine.stopRecordedClip()
        isPlayingMicClip = false
        activeAudioSource = .idle
        audioEngine.btStreamKeepWarm = false
        visualState.withLock { vs in
            vs.lightbarRGB = (0, 0, 0)
            vs.playerLeds = 0
            vs.muteLedMode = 0
        }
        _ = hidBridge.powerOffController()
    }

    private func buildPowerSaveFlags() -> UInt8 {
        var flags: UInt8 = 0
        if powerSaveTouch { flags |= 0x01 }
        if powerSaveMotion { flags |= 0x02 }
        if powerSaveHaptics { flags |= 0x04 }
        if powerSaveAudio { flags |= 0x08 }
        if micMuted { flags |= 0x10 }
        return flags
    }

    // MARK: - Output Send Helpers & Hex Staging

    private func sendOutputSyncUpdatingHex(_ spec: DsOutputSpec) {
        let sent = hidBridge.sendStateOutput(spec)
        guard !sent.isEmpty else { return }
        telemetry.lastRawOutput = sent
        staging.lock.lock()
        staging.lastRawOutput = sent
        staging.hasNewOutputHex = true
        staging.lock.unlock()
    }

    private nonisolated func sendOutputAsyncUpdatingHex(_ spec: DsOutputSpec) {
        hidBridge.sendStateOutputAsync(spec) { [weak self] sent in
            guard let self = self, !sent.isEmpty else { return }
            self.staging.lock.lock()
            self.staging.lastRawOutput = sent
            self.staging.hasNewOutputHex = true
            self.staging.lock.unlock()
            self.scheduleStagingFlush()
        }
    }

    // MARK: - Trigger Spec Builders

    public nonisolated static func makeTriggerSpec(
        mode: UInt8 = UInt8(DS_TRIG_OFF),
        p0: UInt8 = 0,
        p1: UInt8 = 0,
        p2: UInt8 = 0,
        p3: UInt8 = 0,
        p4: UInt8 = 0,
        p5: UInt8 = 0,
        zones: [UInt8] = Array(repeating: 0, count: 10)
    ) -> DsTriggerSpec {
        var spec = DsTriggerSpec()
        spec.mode = mode
        spec.p0 = p0
        spec.p1 = p1
        spec.p2 = p2
        spec.p3 = p3
        spec.p4 = p4
        spec.p5 = p5
        withUnsafeMutableBytes(of: &spec.zones) { buf in
            let count = min(zones.count, buf.count)
            for i in 0..<count {
                buf[i] = zones[i]
            }
        }
        return spec
    }

    private nonisolated static func makeSafecrackerDetentSpec(targetZone: Int) -> DsTriggerSpec {
        let clamped = max(1, min(8, targetZone))
        var zones = [UInt8](repeating: 1, count: 10)
        zones[0] = 0
        if clamped - 1 >= 0 { zones[clamped - 1] = 2 }
        zones[clamped] = 8
        if clamped + 1 < 10 { zones[clamped + 1] = 2 }
        return makeTriggerSpec(mode: UInt8(DS_TRIG_MULTI_FEEDBACK), zones: zones)
    }
}
