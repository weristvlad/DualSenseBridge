import Foundation
import IOKit
import IOKit.hid
import Darwin
import CDualSenseCore

/// Snapshot of live HID link statistics maintained by `HIDBridge`.
public struct HidInputStats: Sendable {
    public var pollRateHz: Double = 0
    public var rttMs: Double = 0
    public var crcOkCount: UInt64 = 0
    public var crcFailCount: UInt64 = 0
    public var droppedSeqCount: UInt64 = 0
}

/// Snapshot emitted when a DualSense controller connects, switches active device, or disconnects.
public struct HidConnectionInfo: Sendable {
    public var connected: Bool
    public var transport: UInt8
    public var productName: String
    public var isEdge: Bool
    public var imuCalibration: DsImuCalibration
    public var pairingInfo: DsPairingInfo
    public var multiPairingInfo: DsMultiPairingInfo
    public var firmwareInfo: DsFirmwareInfo
    public var hardwareInfo: DsHardwareInfo
    public var rawFeatureReports: [UInt8: [UInt8]]

    public static let disconnected = HidConnectionInfo(
        connected: false,
        transport: UInt8(DS_TRANSPORT_UNKNOWN),
        productName: "No DualSense Connected",
        isEdge: false,
        imuCalibration: DsImuCalibration(),
        pairingInfo: DsPairingInfo(),
        multiPairingInfo: DsMultiPairingInfo(),
        firmwareInfo: DsFirmwareInfo(),
        hardwareInfo: DsHardwareInfo(),
        rawFeatureReports: [:]
    )
}

/// Native IOKit HID bridge supporting DualSense (0x0CE6) and DualSense Edge (0x0DF2)
/// over both USB-C and Bluetooth with a dedicated `.userInteractive` RunLoop thread
/// and serialized `.userInteractive` output queue.
public final class HIDBridge: @unchecked Sendable {

    // MARK: - Public Callbacks

    public var onConnectionChanged: ((HidConnectionInfo) -> Void)?
    public var onInputReport: ((DsInputState, [UInt8], HidInputStats) -> Void)?
    public var onBtMicOpus: ((Data) -> Void)?
    public var onKeepAliveSent: ((UInt64) -> Void)?
    public var onFeatureReportsRefreshed: (([UInt8: [UInt8]], DsImuCalibration, DsPairingInfo, DsMultiPairingInfo, DsFirmwareInfo, DsHardwareInfo) -> Void)?

    // MARK: - Internal State

    private final class DeviceCallbackBox {
        unowned let bridge: HIDBridge
        let device: IOHIDDevice
        let transport: UInt8

        init(bridge: HIDBridge, device: IOHIDDevice, transport: UInt8) {
            self.bridge = bridge
            self.device = device
            self.transport = transport
        }
    }

    private struct DeviceEntry {
        let device: IOHIDDevice
        let transport: UInt8
        let productName: String
        let isEdge: Bool
        let inputBuffer: UnsafeMutablePointer<UInt8>
        let bufferSize: Int
        let boxPtr: UnsafeMutableRawPointer
    }

    private let stateLock = NSLock()
    private var devices: [DeviceEntry] = []
    private var activeDevice: IOHIDDevice?
    private var activeTransport: UInt8 = UInt8(DS_TRANSPORT_UNKNOWN)
    private var activeProductName: String = "No DualSense Connected"
    private var activeIsEdge: Bool = false

    private var btSeq: UInt8 = 0
    private var keepAliveTimestamp: UInt32 = 1
    private var keepAlivePings: UInt64 = 0
    private var pendingPings: [(timestamp: UInt32, sentNs: UInt64)] = []

    // PS5-native BT audio state piggybacking: coalesces state updates into 0x36 (0x90 0x3F)
    // while BT audio is streaming so separate 0x31 writes never trigger macOS 33-45 ms BT stalls.
    private var btAudioStreamingActive: Bool = false
    private var pendingBtStateSpec: DsOutputSpec? = nil
    private var pendingBtStateCompletions: [@Sendable ([UInt8]) -> Void] = []

    // Input stats (mutated on HID RunLoop thread, reset under stateLock on device switch)
    private var lastInputNs: UInt64 = 0
    private var pollRateHz: Double = 0
    private var rttMs: Double = 0
    private var crcOkCount: UInt64 = 0
    private var crcFailCount: UInt64 = 0
    private var droppedSeqCount: UInt64 = 0
    private var hasPrevSeq: Bool = false
    private var prevSeqNumber: UInt8 = 0

    // Dedicated high-priority HID RunLoop thread
    private var hidThread: Thread?
    private var hidRunLoop: CFRunLoop?
    private var hidManager: IOHIDManager?
    private let lifecycleLock = NSLock()
    private var isStarted = false
    private var shouldStop = false
    private let stopGroup = DispatchGroup()

    // Dedicated high-priority serial TX queue for IOHIDDeviceSetReport
    private let txQueue = DispatchQueue(label: "ds.hid.tx", qos: .userInteractive)
    private let btScratchPtr: UnsafeMutablePointer<UInt8>
    private let btScratchCap = 600
    private var keepAliveTimer: DispatchSourceTimer?
    private var timebase = mach_timebase_info_data_t()

    public init() {
        mach_timebase_info(&timebase)
        btScratchPtr = UnsafeMutablePointer<UInt8>.allocate(capacity: btScratchCap)
        btScratchPtr.initialize(repeating: 0, count: btScratchCap)
    }

    deinit {
        stop()
        btScratchPtr.deinitialize(count: btScratchCap)
        btScratchPtr.deallocate()
    }

    // MARK: - Lifecycle

    public func start() {
        lifecycleLock.lock()
        if isStarted {
            lifecycleLock.unlock()
            return
        }
        isStarted = true
        shouldStop = false
        lifecycleLock.unlock()

        stopGroup.enter()
        let thread = Thread { [weak self] in
            self?.runHidLoop()
        }
        thread.name = "DualSense.HIDRunLoop"
        thread.qualityOfService = .userInteractive
        self.hidThread = thread
        thread.start()
    }

    public func stop() {
        lifecycleLock.lock()
        guard isStarted else {
            lifecycleLock.unlock()
            return
        }
        isStarted = false
        shouldStop = true
        let rl = hidRunLoop
        lifecycleLock.unlock()

        stopKeepAliveTimer()

        if let rl = rl {
            CFRunLoopPerformBlock(rl, CFRunLoopMode.defaultMode.rawValue) { [weak self] in
                self?.teardownOnHidThread()
                CFRunLoopStop(rl)
            }
            CFRunLoopWakeUp(rl)
            _ = stopGroup.wait(timeout: .now() + 1.0)
        }
        hidThread = nil
    }

    // MARK: - Public Status & Sequence Helpers

    public var currentTransport: UInt8 {
        stateLock.lock()
        let t = activeTransport
        stateLock.unlock()
        return t
    }

    public var isConnected: Bool {
        stateLock.lock()
        let ok = activeDevice != nil
        stateLock.unlock()
        return ok
    }

    /// Thread-safe rolling 4-bit BT report sequence counter shared across 0x31, 0x32, 0x36, 0x39.
    public func nextBtSeq() -> UInt8 {
        stateLock.lock()
        let seq = btSeq & 0x0F
        btSeq = (btSeq &+ 1) & 0x0F
        stateLock.unlock()
        return seq
    }

    // MARK: - Output Reporting & PS5-Native BT State Piggybacking

    /// Marks whether the real-time BT audio thread is actively transmitting packets.
    /// While active, BT state updates coalesce into pending 0x90 blocks embedded inside 0x36 packets.
    public func setBtAudioStreamingActive(_ active: Bool) {
        var flushSpec: DsOutputSpec? = nil
        var flushCompletions: [@Sendable ([UInt8]) -> Void] = []
        stateLock.lock()
        btAudioStreamingActive = active
        if !active, let pending = pendingBtStateSpec {
            flushSpec = pending
            flushCompletions = pendingBtStateCompletions
            pendingBtStateSpec = nil
            pendingBtStateCompletions.removeAll(keepingCapacity: true)
        }
        stateLock.unlock()

        if let spec = flushSpec {
            txQueue.async { [weak self] in
                guard let self = self else { return }
                let sent = self.encodeAndSendStateSync(spec)
                if !sent.isEmpty {
                    for cb in flushCompletions { cb(sent) }
                }
            }
        }
    }

    /// Atomically steals any pending BT state update so `AudioEngine` can embed it as `0x90 0x3F` inside `0x36`.
    public func takePendingBtStateForEmbed() -> (DsOutputSpec, [@Sendable ([UInt8]) -> Void])? {
        stateLock.lock()
        guard let spec = pendingBtStateSpec else {
            stateLock.unlock()
            return nil
        }
        pendingBtStateSpec = nil
        let completions = pendingBtStateCompletions
        pendingBtStateCompletions.removeAll(keepingCapacity: true)
        if spec.host_timestamp != 0 {
            recordPendingPingLocked(timestamp: spec.host_timestamp, sentNs: DispatchTime.now().uptimeNanoseconds)
        }
        stateLock.unlock()
        return (spec, completions)
    }

    private static func mergeOutputSpec(base: inout DsOutputSpec, incoming: DsOutputSpec) {
        if incoming.update_rumble {
            base.update_rumble = true
            base.audio_haptics_mode = incoming.audio_haptics_mode
            base.use_rumble_v2 = incoming.use_rumble_v2
            base.motor_right = incoming.motor_right
            base.motor_left = incoming.motor_left
        }
        if incoming.update_r2_trigger {
            base.update_r2_trigger = true
            base.r2_trigger = incoming.r2_trigger
        }
        if incoming.update_l2_trigger {
            base.update_l2_trigger = true
            base.l2_trigger = incoming.l2_trigger
        }
        if incoming.update_motor_power {
            base.update_motor_power = true
            base.trigger_power_reduction = incoming.trigger_power_reduction
            base.haptic_power_reduction = incoming.haptic_power_reduction
            base.haptic_low_pass_filter = incoming.haptic_low_pass_filter
        }
        if incoming.update_lightbar {
            base.update_lightbar = true
            base.lightbar_r = incoming.lightbar_r
            base.lightbar_g = incoming.lightbar_g
            base.lightbar_b = incoming.lightbar_b
        }
        if incoming.update_lightbar_setup {
            base.update_lightbar_setup = true
            base.lightbar_setup = incoming.lightbar_setup
        }
        if incoming.release_leds {
            base.release_leds = true
        }
        if incoming.update_player_leds {
            base.update_player_leds = true
            base.player_leds = incoming.player_leds
            base.led_brightness = incoming.led_brightness
        }
        if incoming.update_mute_led {
            base.update_mute_led = true
            base.mute_led = incoming.mute_led
        }
        if incoming.update_headphone_vol {
            base.update_headphone_vol = true
            base.headphone_volume = incoming.headphone_volume
        }
        if incoming.update_speaker_vol {
            base.update_speaker_vol = true
            base.speaker_volume = incoming.speaker_volume
        }
        if incoming.update_mic_vol {
            base.update_mic_vol = true
            base.mic_volume = incoming.mic_volume
        }
        if incoming.update_audio_control {
            base.update_audio_control = true
            base.mic_select = incoming.mic_select
            base.echo_cancellation = incoming.echo_cancellation
            base.noise_cancellation = incoming.noise_cancellation
            base.output_path = incoming.output_path
            base.input_path = incoming.input_path
        }
        if incoming.update_audio_control2 {
            base.update_audio_control2 = true
            base.speaker_preamp_gain = incoming.speaker_preamp_gain
            base.beamforming = incoming.beamforming
        }
        if incoming.update_power_save {
            base.update_power_save = true
            base.power_save_flags = incoming.power_save_flags
        }
        if incoming.host_timestamp != 0 {
            base.host_timestamp = incoming.host_timestamp
        }
    }

    private func enqueueForBtAudioEmbedIfActive(
        _ spec: DsOutputSpec,
        completion: (@Sendable ([UInt8]) -> Void)?
    ) -> Bool {
        stateLock.lock()
        let shouldEmbed = (activeDevice != nil)
            && (activeTransport == UInt8(DS_TRANSPORT_BLUETOOTH))
            && btAudioStreamingActive
        if shouldEmbed {
            if var existing = pendingBtStateSpec {
                Self.mergeOutputSpec(base: &existing, incoming: spec)
                pendingBtStateSpec = existing
            } else {
                pendingBtStateSpec = spec
            }
            if let completion = completion {
                pendingBtStateCompletions.append(completion)
                if pendingBtStateCompletions.count > 16 {
                    pendingBtStateCompletions.removeFirst(pendingBtStateCompletions.count - 16)
                }
            }
        }
        stateLock.unlock()
        return shouldEmbed
    }

    /// Encodes USB 63B or BT 78B output report. When BT audio is actively streaming (and `bypassAudioEmbed == false`),
    /// coalesces state into the next PS5-native `0x36` embedded `0x90` packet to prevent macOS BT audio stalls.
    @discardableResult
    public func sendStateOutput(_ spec: DsOutputSpec, bypassAudioEmbed: Bool = false) -> [UInt8] {
        if !bypassAudioEmbed && enqueueForBtAudioEmbedIfActive(spec, completion: nil) {
            var mutableSpec = spec
            var preview = [UInt8](repeating: 0, count: Int(DS_REPORT_BT_OUT_SIZE))
            ds_encode_output_bt(&mutableSpec, 0, &preview)
            return preview
        }
        var result: [UInt8] = []
        txQueue.sync {
            result = encodeAndSendStateSync(spec)
        }
        return result
    }

    /// Non-blocking variant for time-critical callers (e.g. HID input thread & Games Arcade).
    /// Automatically embeds into `0x36` while BT audio is streaming for zero-stall wireless audio.
    public func sendStateOutputAsync(_ spec: DsOutputSpec, completion: (@Sendable ([UInt8]) -> Void)? = nil) {
        if enqueueForBtAudioEmbedIfActive(spec, completion: completion) {
            return
        }
        txQueue.async { [weak self] in
            guard let self = self else { return }
            let sent = self.encodeAndSendStateSync(spec)
            if !sent.isEmpty {
                completion?(sent)
            }
        }
    }

    /// Writes a prebuilt BT report (0x32 / 0x36 / 0x39) on `txQueue` and returns the write duration in milliseconds.
    @discardableResult
    public func sendRawBtReport(reportId: UInt8, bytes: [UInt8]) -> Double {
        guard !bytes.isEmpty else { return 0 }
        var durationMs: Double = 0
        txQueue.sync {
            stateLock.lock()
            let dev = activeDevice
            let transport = activeTransport
            stateLock.unlock()

            guard let dev = dev, transport == UInt8(DS_TRANSPORT_BLUETOOTH) else { return }
            let t0 = mach_absolute_time()
            bytes.withUnsafeBufferPointer { buf in
                guard let base = buf.baseAddress else { return }
                _ = IOHIDDeviceSetReport(dev, kIOHIDReportTypeOutput, CFIndex(reportId), base, buf.count)
            }
            let t1 = mach_absolute_time()
            durationMs = ticksToMs(t1 &- t0)
        }
        return durationMs
    }

    /// Atomically allocates `nextBtSeq()` on `txQueue`, invokes `builder(seq, ptr)` into a zero-alloc scratch buffer,
    /// sends the BT HID output report, and returns the exact write duration in milliseconds.
    @discardableResult
    public func sendBtPacketWithSeq(
        reportId: UInt8,
        size: Int,
        builder: (_ seq: UInt8, _ outPtr: UnsafeMutablePointer<UInt8>) -> Void
    ) -> Double {
        guard size > 0 && size <= btScratchCap else { return 0 }
        var durationMs: Double = 0
        txQueue.sync {
            stateLock.lock()
            let dev = activeDevice
            let transport = activeTransport
            stateLock.unlock()

            guard let dev = dev, transport == UInt8(DS_TRANSPORT_BLUETOOTH) else { return }
            let seq = nextBtSeq()
            builder(seq, btScratchPtr)

            let t0 = mach_absolute_time()
            _ = IOHIDDeviceSetReport(dev, kIOHIDReportTypeOutput, CFIndex(reportId), btScratchPtr, size)
            let t1 = mach_absolute_time()
            durationMs = ticksToMs(t1 &- t0)
        }
        return durationMs
    }

    public func sendBtAudioControlPacket(micEnabled: Bool) {
        sendBtPacketWithSeq(reportId: 0x32, size: Int(DS_REPORT_BT_0x32_SIZE)) { seq, ptr in
            ds_bt_build_audio_control(seq, micEnabled, ptr)
        }
    }

    public func sendManualKeepAlivePing() {
        txQueue.async { [weak self] in
            self?.sendKeepAlivePingOnTxQueue(allowUsb: true)
        }
    }

    /// Quietly clears LEDs/triggers/audio and powers off a Bluetooth DualSense via Feature Report `0x08` (CRC seed `0x53`).
    /// Returns `true` if the power-off feature report was accepted by IOKit HID.
    @discardableResult
    public func powerOffController() -> Bool {
        stopKeepAliveTimer()
        stateLock.lock()
        btAudioStreamingActive = false
        pendingBtStateSpec = nil
        pendingBtStateCompletions.removeAll()
        stateLock.unlock()
        var succeeded = false
        txQueue.sync {
            stateLock.lock()
            let dev = activeDevice
            let transport = activeTransport
            stateLock.unlock()
            guard let dev = dev else { return }

            // Silently clear triggers, rumble, LEDs, and mute audio/haptics before shutdown
            var quietSpec = DsOutputSpec()
            quietSpec.update_rumble = true
            quietSpec.audio_haptics_mode = false
            quietSpec.motor_left = 0
            quietSpec.motor_right = 0
            quietSpec.update_l2_trigger = true
            quietSpec.l2_trigger.mode = UInt8(DS_TRIG_OFF)
            quietSpec.update_r2_trigger = true
            quietSpec.r2_trigger.mode = UInt8(DS_TRIG_OFF)
            quietSpec.update_lightbar = true
            quietSpec.lightbar_r = 0
            quietSpec.lightbar_g = 0
            quietSpec.lightbar_b = 0
            quietSpec.update_player_leds = true
            quietSpec.player_leds = 0x20
            quietSpec.update_mute_led = true
            quietSpec.mute_led = 0
            quietSpec.update_power_save = true
            quietSpec.power_save_flags = 0x1C // Mute haptics, audio, mic cleanly
            _ = encodeAndSendStateSync(quietSpec)

            if transport == UInt8(DS_TRANSPORT_BLUETOOTH) {
                var feat = [UInt8](repeating: 0, count: 48)
                ds_encode_power_off_feature(&feat)
                let kr: IOReturn = feat.withUnsafeBufferPointer { buf in
                    guard let base = buf.baseAddress else { return kIOReturnBadArgument }
                    return IOHIDDeviceSetReport(dev, kIOHIDReportTypeFeature, CFIndex(0x08), base, buf.count)
                }
                succeeded = (kr == kIOReturnSuccess)
            }
        }
        return succeeded
    }

    /// Reads an arbitrary Feature Report synchronously from the active controller.
    public func readFeatureReport(id: UInt8, size: Int) -> [UInt8]? {
        var out: [UInt8]?
        txQueue.sync {
            stateLock.lock()
            let dev = activeDevice
            stateLock.unlock()
            guard let dev = dev else { return }
            out = Self.readFeatureReportDirect(device: dev, id: id, size: size)
        }
        return out
    }

    /// Re-reads all documented Feature Reports (0x05, 0x09, 0x0B, 0x20, 0x22) and publishes parsed structs.
    public func refreshFeatureReports() {
        txQueue.async { [weak self] in
            guard let self = self else { return }
            self.stateLock.lock()
            let dev = self.activeDevice
            let transport = self.activeTransport
            self.stateLock.unlock()

            guard let dev = dev else { return }
            let isBt = (transport == UInt8(DS_TRANSPORT_BLUETOOTH))
            let bundle = Self.readAllFeatureReports(device: dev, isBt: isBt)
            self.onFeatureReportsRefreshed?(
                bundle.raw,
                bundle.calibration,
                bundle.pairing,
                bundle.multiPairing,
                bundle.firmware,
                bundle.hardware
            )
        }
    }

    // MARK: - Private TX Helpers (Called on txQueue)

    private func encodeAndSendStateSync(_ spec: DsOutputSpec) -> [UInt8] {
        stateLock.lock()
        let dev = activeDevice
        let transport = activeTransport
        if spec.host_timestamp != 0 {
            recordPendingPingLocked(timestamp: spec.host_timestamp, sentNs: DispatchTime.now().uptimeNanoseconds)
        }
        stateLock.unlock()

        guard let dev = dev, transport != UInt8(DS_TRANSPORT_UNKNOWN) else { return [] }

        var mutableSpec = spec
        if transport == UInt8(DS_TRANSPORT_USB) {
            var buf = [UInt8](repeating: 0, count: Int(DS_REPORT_USB_OUT_SIZE))
            ds_encode_output_usb(&mutableSpec, &buf)
            buf.withUnsafeBufferPointer { ptr in
                guard let base = ptr.baseAddress else { return }
                _ = IOHIDDeviceSetReport(dev, kIOHIDReportTypeOutput, CFIndex(base[0]), base, ptr.count)
            }
            return buf
        } else {
            let seq = nextBtSeq()
            var buf = [UInt8](repeating: 0, count: Int(DS_REPORT_BT_OUT_SIZE))
            ds_encode_output_bt(&mutableSpec, seq, &buf)
            buf.withUnsafeBufferPointer { ptr in
                guard let base = ptr.baseAddress else { return }
                _ = IOHIDDeviceSetReport(dev, kIOHIDReportTypeOutput, CFIndex(base[0]), base, ptr.count)
            }
            return buf
        }
    }

    private func sendKeepAlivePingOnTxQueue(allowUsb: Bool) {
        stateLock.lock()
        let dev = activeDevice
        let transport = activeTransport
        guard dev != nil else {
            stateLock.unlock()
            return
        }
        if transport != UInt8(DS_TRANSPORT_BLUETOOTH) && !allowUsb {
            stateLock.unlock()
            return
        }
        keepAliveTimestamp &+= 1
        if keepAliveTimestamp == 0 { keepAliveTimestamp = 1 }
        let ts = keepAliveTimestamp
        keepAlivePings &+= 1
        let pingCount = keepAlivePings
        let embedInAudio = (transport == UInt8(DS_TRANSPORT_BLUETOOTH)) && btAudioStreamingActive
        if !embedInAudio {
            recordPendingPingLocked(timestamp: ts, sentNs: DispatchTime.now().uptimeNanoseconds)
        }
        stateLock.unlock()

        if embedInAudio {
            var pingSpec = DsOutputSpec()
            pingSpec.host_timestamp = ts
            _ = enqueueForBtAudioEmbedIfActive(pingSpec, completion: nil)
            onKeepAliveSent?(pingCount)
            return
        }

        if transport == UInt8(DS_TRANSPORT_BLUETOOTH) {
            let seq = nextBtSeq()
            ds_encode_keepalive_bt(seq, ts, btScratchPtr)
            if let dev = activeDeviceSnapshot() {
                _ = IOHIDDeviceSetReport(
                    dev,
                    kIOHIDReportTypeOutput,
                    CFIndex(0x31),
                    btScratchPtr,
                    Int(DS_REPORT_BT_OUT_SIZE)
                )
            }
        } else if allowUsb {
            var spec = DsOutputSpec()
            spec.host_timestamp = ts
            _ = encodeAndSendStateSync(spec)
        }

        onKeepAliveSent?(pingCount)
    }

    private func activeDeviceSnapshot() -> IOHIDDevice? {
        stateLock.lock()
        let d = activeDevice
        stateLock.unlock()
        return d
    }

    private func recordPendingPingLocked(timestamp: UInt32, sentNs: UInt64) {
        pendingPings.append((timestamp: timestamp, sentNs: sentNs))
        if pendingPings.count > 32 {
            pendingPings.removeFirst(pendingPings.count - 32)
        }
    }

    private func startKeepAliveTimer() {
        stopKeepAliveTimer()
        let timer = DispatchSource.makeTimerSource(queue: txQueue)
        timer.schedule(deadline: .now() + 8.0, repeating: 8.0, leeway: .milliseconds(50))
        timer.setEventHandler { [weak self] in
            self?.sendKeepAlivePingOnTxQueue(allowUsb: false)
        }
        keepAliveTimer = timer
        timer.resume()
    }

    private func stopKeepAliveTimer() {
        keepAliveTimer?.cancel()
        keepAliveTimer = nil
    }

    private func ticksToMs(_ ticks: UInt64) -> Double {
        let ns = Double(ticks) * Double(timebase.numer) / Double(max(1, timebase.denom))
        return ns / 1_000_000.0
    }

    // MARK: - Dedicated HID RunLoop Thread

    private func runHidLoop() {
        defer { stopGroup.leave() }

        pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0)
        let rl = CFRunLoopGetCurrent()!

        lifecycleLock.lock()
        hidRunLoop = rl
        let alreadyStopped = shouldStop
        lifecycleLock.unlock()

        if alreadyStopped { return }

        // Keep RunLoop alive even when zero controllers are attached
        let dummyPort = NSMachPort()
        RunLoop.current.add(dummyPort, forMode: .default)

        let manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        hidManager = manager

        let matching: [[String: Any]] = [
            [
                kIOHIDVendorIDKey as String: Int(DS_SONY_VID),
                kIOHIDProductIDKey as String: Int(DS_DUALSENSE_PID)
            ],
            [
                kIOHIDVendorIDKey as String: Int(DS_SONY_VID),
                kIOHIDProductIDKey as String: Int(DS_DUALSENSE_EDGE_PID)
            ]
        ]
        IOHIDManagerSetDeviceMatchingMultiple(manager, matching as CFArray)

        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        IOHIDManagerRegisterDeviceMatchingCallback(manager, { context, _, _, device in
            guard let context = context else { return }
            let bridge = Unmanaged<HIDBridge>.fromOpaque(context).takeUnretainedValue()
            bridge.handleDeviceMatched(device)
        }, selfPtr)

        IOHIDManagerRegisterDeviceRemovalCallback(manager, { context, _, _, device in
            guard let context = context else { return }
            let bridge = Unmanaged<HIDBridge>.fromOpaque(context).takeUnretainedValue()
            bridge.handleDeviceRemoved(device)
        }, selfPtr)

        IOHIDManagerScheduleWithRunLoop(manager, rl, CFRunLoopMode.defaultMode.rawValue)
        _ = IOHIDManagerOpen(manager, IOOptionBits(kIOHIDOptionsTypeNone))

        // Process initially connected devices synchronously if present
        if let deviceSet = IOHIDManagerCopyDevices(manager) as? Set<IOHIDDevice> {
            for dev in deviceSet {
                handleDeviceMatched(dev)
            }
        }

        CFRunLoopRun()
    }

    private func teardownOnHidThread() {
        let rl = CFRunLoopGetCurrent()!

        stateLock.lock()
        let allEntries = devices
        devices.removeAll()
        activeDevice = nil
        activeTransport = UInt8(DS_TRANSPORT_UNKNOWN)
        stateLock.unlock()

        for entry in allEntries {
            IOHIDDeviceRegisterInputReportCallback(entry.device, entry.inputBuffer, entry.bufferSize, nil, nil)
            IOHIDDeviceUnscheduleFromRunLoop(entry.device, rl, CFRunLoopMode.defaultMode.rawValue)
            IOHIDDeviceClose(entry.device, IOOptionBits(kIOHIDOptionsTypeNone))
            entry.inputBuffer.deinitialize(count: entry.bufferSize)
            entry.inputBuffer.deallocate()
            Unmanaged<DeviceCallbackBox>.fromOpaque(entry.boxPtr).release()
        }

        if let manager = hidManager {
            IOHIDManagerRegisterDeviceMatchingCallback(manager, nil, nil)
            IOHIDManagerRegisterDeviceRemovalCallback(manager, nil, nil)
            IOHIDManagerUnscheduleFromRunLoop(manager, rl, CFRunLoopMode.defaultMode.rawValue)
            IOHIDManagerClose(manager, IOOptionBits(kIOHIDOptionsTypeNone))
            hidManager = nil
        }
    }

    // MARK: - Device Hotplug Handlers (HID RunLoop Thread)

    private func handleDeviceMatched(_ device: IOHIDDevice) {
        stateLock.lock()
        let alreadyTracked = devices.contains { CFEqual($0.device, device) }
        stateLock.unlock()
        if alreadyTracked { return }

        let openResult = IOHIDDeviceOpen(device, IOOptionBits(kIOHIDOptionsTypeNone))
        guard openResult == kIOReturnSuccess else { return }

        let transportStr = (IOHIDDeviceGetProperty(device, kIOHIDTransportKey as CFString) as? String ?? "").lowercased()
        let maxInputSize = (IOHIDDeviceGetProperty(device, kIOHIDMaxInputReportSizeKey as CFString) as? NSNumber)?.intValue ?? 64
        let transport: UInt8
        if transportStr.contains("usb") {
            transport = UInt8(DS_TRANSPORT_USB)
        } else if transportStr.contains("bluetooth") {
            transport = UInt8(DS_TRANSPORT_BLUETOOTH)
        } else {
            transport = maxInputSize >= 78 ? UInt8(DS_TRANSPORT_BLUETOOTH) : UInt8(DS_TRANSPORT_USB)
        }

        let pid = (IOHIDDeviceGetProperty(device, kIOHIDProductIDKey as CFString) as? NSNumber)?.intValue ?? Int(DS_DUALSENSE_PID)
        let isEdge = (pid == Int(DS_DUALSENSE_EDGE_PID))
        let defaultName = isEdge ? "DualSense Edge" : "DualSense Wireless Controller"
        let productName = IOHIDDeviceGetProperty(device, kIOHIDProductKey as CFString) as? String ?? defaultName

        let bufSize = 1024
        let inputBuffer = UnsafeMutablePointer<UInt8>.allocate(capacity: bufSize)
        inputBuffer.initialize(repeating: 0, count: bufSize)

        let box = DeviceCallbackBox(bridge: self, device: device, transport: transport)
        let boxPtr = Unmanaged.passRetained(box).toOpaque()

        IOHIDDeviceScheduleWithRunLoop(device, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        IOHIDDeviceRegisterInputReportCallback(device, inputBuffer, bufSize, { context, result, _, _, _, report, reportLength in
            guard result == kIOReturnSuccess, let context = context, reportLength > 0 else { return }
            let box = Unmanaged<DeviceCallbackBox>.fromOpaque(context).takeUnretainedValue()
            box.bridge.handleInputReport(
                from: box.device,
                transport: box.transport,
                report: report,
                length: Int(reportLength)
            )
        }, boxPtr)

        let entry = DeviceEntry(
            device: device,
            transport: transport,
            productName: productName,
            isEdge: isEdge,
            inputBuffer: inputBuffer,
            bufferSize: bufSize,
            boxPtr: boxPtr
        )

        stateLock.lock()
        devices.append(entry)
        // Prefer USB-C if connected alongside Bluetooth, or activate if none active
        let shouldActivate = (activeDevice == nil) ||
            (transport == UInt8(DS_TRANSPORT_USB) && activeTransport != UInt8(DS_TRANSPORT_USB))
        stateLock.unlock()

        if shouldActivate {
            activateDevice(entry)
        }
    }

    private func handleDeviceRemoved(_ device: IOHIDDevice) {
        stateLock.lock()
        guard let idx = devices.firstIndex(where: { CFEqual($0.device, device) }) else {
            stateLock.unlock()
            return
        }
        let removed = devices.remove(at: idx)
        let wasActive = activeDevice.map { CFEqual($0, device) } ?? false
        if wasActive {
            activeDevice = nil
            activeTransport = UInt8(DS_TRANSPORT_UNKNOWN)
            activeProductName = "No DualSense Connected"
            activeIsEdge = false
            btAudioStreamingActive = false
            pendingBtStateSpec = nil
            pendingBtStateCompletions.removeAll()
        }
        let fallback = devices.first(where: { $0.transport == UInt8(DS_TRANSPORT_USB) }) ?? devices.first
        stateLock.unlock()

        IOHIDDeviceRegisterInputReportCallback(removed.device, removed.inputBuffer, removed.bufferSize, nil, nil)
        IOHIDDeviceUnscheduleFromRunLoop(removed.device, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        IOHIDDeviceClose(removed.device, IOOptionBits(kIOHIDOptionsTypeNone))
        removed.inputBuffer.deinitialize(count: removed.bufferSize)
        removed.inputBuffer.deallocate()
        Unmanaged<DeviceCallbackBox>.fromOpaque(removed.boxPtr).release()

        if wasActive {
            stopKeepAliveTimer()
            if let fallback = fallback {
                activateDevice(fallback)
            } else {
                resetInputStats()
                onConnectionChanged?(.disconnected)
            }
        }
    }

    private func activateDevice(_ entry: DeviceEntry) {
        resetInputStats()

        stateLock.lock()
        activeDevice = entry.device
        activeTransport = entry.transport
        activeProductName = entry.productName
        activeIsEdge = entry.isEdge
        pendingPings.removeAll()
        btAudioStreamingActive = false
        pendingBtStateSpec = nil
        pendingBtStateCompletions.removeAll()
        stateLock.unlock()

        let isBt = (entry.transport == UInt8(DS_TRANSPORT_BLUETOOTH))
        // Reading Feature Reports 0x05/0x09/0x0B/0x20/0x22 also transitions Bluetooth DualSense to 0x31 Enhanced Mode.
        let bundle = Self.readAllFeatureReports(device: entry.device, isBt: isBt)

        let info = HidConnectionInfo(
            connected: true,
            transport: entry.transport,
            productName: entry.productName,
            isEdge: entry.isEdge,
            imuCalibration: bundle.calibration,
            pairingInfo: bundle.pairing,
            multiPairingInfo: bundle.multiPairing,
            firmwareInfo: bundle.firmware,
            hardwareInfo: bundle.hardware,
            rawFeatureReports: bundle.raw
        )

        // Initialize Bluetooth LED unlock + initial audio mixer + motor power + 0x32 audio control
        txQueue.async { [weak self] in
            guard let self = self else { return }
            self.sendInitialControllerSetup(isBt: isBt)
            if isBt {
                self.startKeepAliveTimer()
            } else {
                self.stopKeepAliveTimer()
            }
        }

        onConnectionChanged?(info)
    }

    private func sendInitialControllerSetup(isBt: Bool) {
        // Step 1: Audio routing, speaker/HP volumes, full motor power, and BT LED LightOut unlock
        var initSpec = DsOutputSpec()
        initSpec.update_rumble = true
        initSpec.audio_haptics_mode = true
        initSpec.use_rumble_v2 = true
        initSpec.update_motor_power = true
        initSpec.trigger_power_reduction = 0
        initSpec.haptic_power_reduction = 0
        initSpec.haptic_low_pass_filter = true

        initSpec.update_audio_control = true
        initSpec.mic_select = 0
        initSpec.echo_cancellation = false
        initSpec.noise_cancellation = true
        initSpec.output_path = 3 // SpeakerOnly default
        initSpec.input_path = 0

        initSpec.update_audio_control2 = true
        initSpec.speaker_preamp_gain = 2
        initSpec.beamforming = true

        initSpec.update_headphone_vol = true
        initSpec.headphone_volume = 110
        initSpec.update_speaker_vol = true
        initSpec.speaker_volume = 0x60 // Safe loud PS5 speaker range (0x3D..0x64)
        initSpec.update_mic_vol = true
        initSpec.mic_volume = 52

        initSpec.update_power_save = true
        initSpec.power_save_flags = 0x10 // Explicitly unmute speaker, headphones & haptics (mic muted until enabled)

        if isBt {
            initSpec.update_lightbar_setup = true
            initSpec.lightbar_setup = 0x02 // LightOut unlocks manual RGB over Bluetooth
        }
        _ = encodeAndSendStateSync(initSpec)

        // Step 2: Apply initial RGB Lightbar & Player 1 LED cleanly after LightOut unlock
        var ledSpec = DsOutputSpec()
        ledSpec.update_lightbar = true
        ledSpec.lightbar_r = 0
        ledSpec.lightbar_g = 140
        ledSpec.lightbar_b = 255
        ledSpec.update_player_leds = true
        ledSpec.player_leds = 0x04 | 0x20
        ledSpec.led_brightness = 0
        ledSpec.update_mute_led = true
        ledSpec.mute_led = 0
        _ = encodeAndSendStateSync(ledSpec)

        if isBt {
            // Enable BT 0x32 audio/haptics subsystem
            let seq = nextBtSeq()
            ds_bt_build_audio_control(seq, false, btScratchPtr)
            if let dev = activeDeviceSnapshot() {
                _ = IOHIDDeviceSetReport(
                    dev,
                    kIOHIDReportTypeOutput,
                    CFIndex(0x32),
                    btScratchPtr,
                    Int(DS_REPORT_BT_0x32_SIZE)
                )
            }
        }
    }

    private func resetInputStats() {
        lastInputNs = 0
        pollRateHz = 0
        rttMs = 0
        crcOkCount = 0
        crcFailCount = 0
        droppedSeqCount = 0
        hasPrevSeq = false
        prevSeqNumber = 0
    }

    // MARK: - Input Packet Processing (HID RunLoop Thread)

    private func handleInputReport(
        from device: IOHIDDevice,
        transport: UInt8,
        report: UnsafeMutablePointer<UInt8>,
        length: Int
    ) {
        stateLock.lock()
        let isActive = activeDevice.map { CFEqual($0, device) } ?? false
        stateLock.unlock()
        guard isActive, length > 0 else { return }

        let kind = ds_classify_input(report, length, transport)
        if kind == UInt8(DS_PACKET_BT_MIC_OPUS) {
            if length > 7 {
                let opusData = Data(bytes: report.advanced(by: 3), count: length - 7)
                onBtMicOpus?(opusData)
            }
            return
        }

        guard kind == UInt8(DS_PACKET_STATE) else { return }

        var input = DsInputState()
        guard ds_parse_input(report, length, transport, &input) else { return }

        let nowNs = DispatchTime.now().uptimeNanoseconds
        if lastInputNs != 0 && nowNs > lastInputNs {
            let dtNs = nowNs &- lastInputNs
            if dtNs >= 200_000 && dtNs <= 500_000_000 {
                let instHz = 1_000_000_000.0 / Double(dtNs)
                pollRateHz = pollRateHz == 0 ? instHz : (pollRateHz * 0.92 + instHz * 0.08)
            }
        }
        lastInputNs = nowNs

        if input.is_enhanced {
            if input.crc_valid {
                crcOkCount &+= 1
            } else {
                crcFailCount &+= 1
            }

            if hasPrevSeq {
                let diff = input.seq_number &- prevSeqNumber
                if diff > 1 && diff < 64 {
                    droppedSeqCount &+= UInt64(diff - 1)
                }
            }
            prevSeqNumber = input.seq_number
            hasPrevSeq = true
        }

        if input.host_timestamp_echo != 0 {
            let echo = input.host_timestamp_echo
            stateLock.lock()
            if let matchIdx = pendingPings.lastIndex(where: { $0.timestamp == echo }) {
                let sentNs = pendingPings[matchIdx].sentNs
                if nowNs >= sentNs {
                    rttMs = Double(nowNs - sentNs) / 1_000_000.0
                }
                pendingPings.removeSubrange(0...matchIdx)
            }
            stateLock.unlock()
        }

        let rawBytes = Array(UnsafeBufferPointer(start: report, count: length))
        let stats = HidInputStats(
            pollRateHz: pollRateHz,
            rttMs: rttMs,
            crcOkCount: crcOkCount,
            crcFailCount: crcFailCount,
            droppedSeqCount: droppedSeqCount
        )
        onInputReport?(input, rawBytes, stats)
    }

    // MARK: - Feature Report Reading

    private struct FeatureReportBundle {
        var raw: [UInt8: [UInt8]] = [:]
        var calibration = DsImuCalibration()
        var pairing = DsPairingInfo()
        var multiPairing = DsMultiPairingInfo()
        var firmware = DsFirmwareInfo()
        var hardware = DsHardwareInfo()
    }

    private static func readFeatureReportDirect(device: IOHIDDevice, id: UInt8, size: Int) -> [UInt8]? {
        let cap = max(size, 64)
        var buf = [UInt8](repeating: 0, count: cap)
        buf[0] = id
        var reportLen = CFIndex(size)
        let kr = buf.withUnsafeMutableBufferPointer { ptr -> IOReturn in
            guard let base = ptr.baseAddress else { return kIOReturnBadArgument }
            return IOHIDDeviceGetReport(device, kIOHIDReportTypeFeature, CFIndex(id), base, &reportLen)
        }
        guard kr == kIOReturnSuccess, reportLen > 0 else { return nil }
        return Array(buf.prefix(Int(reportLen)))
    }

    private static func readAllFeatureReports(device: IOHIDDevice, isBt: Bool) -> FeatureReportBundle {
        var bundle = FeatureReportBundle()

        if let raw05 = readFeatureReportDirect(device: device, id: 0x05, size: 41) {
            bundle.raw[0x05] = raw05
            raw05.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    _ = ds_parse_calibration(base, ptr.count, isBt, &bundle.calibration)
                }
            }
        }
        if let raw09 = readFeatureReportDirect(device: device, id: 0x09, size: 20) {
            bundle.raw[0x09] = raw09
            raw09.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    _ = ds_parse_pairing(base, ptr.count, isBt, &bundle.pairing)
                }
            }
        }
        if let raw0B = readFeatureReportDirect(device: device, id: 0x0B, size: 42) {
            bundle.raw[0x0B] = raw0B
            raw0B.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    _ = ds_parse_multi_pairing(base, ptr.count, isBt, &bundle.multiPairing)
                }
            }
        }
        if let raw20 = readFeatureReportDirect(device: device, id: 0x20, size: 64) {
            bundle.raw[0x20] = raw20
            raw20.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    _ = ds_parse_firmware_info(base, ptr.count, isBt, &bundle.firmware)
                }
            }
        }
        if let raw22 = readFeatureReportDirect(device: device, id: 0x22, size: 64) {
            bundle.raw[0x22] = raw22
            raw22.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    _ = ds_parse_hardware_info(base, ptr.count, isBt, &bundle.hardware)
                }
            }
        }

        return bundle
    }
}
