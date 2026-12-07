import Foundation
import AudioToolbox
import CoreAudio
import AVFoundation
import Darwin
import CDualSenseCore

// MARK: - Native Apple AudioToolbox Opus Codec Wrappers

/// Encodes 480 stereo Float32 @ 48 kHz PCM frames into exact 200-byte CBR CELT Opus frames (`TOC = 0xF4`).
public final class OpusSpeakerEncoder: @unchecked Sendable {
    private let lock = NSLock()
    private var converter: AudioConverterRef?
    private let outScratch: UnsafeMutablePointer<UInt8>
    private let outScratchCap = 512

    private struct InputState {
        var pcmPtr: UnsafePointer<Float>
        var frameCount: UInt32
        var consumed: Bool
    }

    public init() {
        outScratch = UnsafeMutablePointer<UInt8>.allocate(capacity: outScratchCap)
        outScratch.initialize(repeating: 0, count: outScratchCap)

        var inASBD = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 8,
            mFramesPerPacket: 1,
            mBytesPerFrame: 8,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 32,
            mReserved: 0
        )
        var outASBD = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatOpus,
            mFormatFlags: 0,
            mBytesPerPacket: 0,
            mFramesPerPacket: 480,
            mBytesPerFrame: 0,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 0,
            mReserved: 0
        )

        var conv: AudioConverterRef?
        let st = AudioConverterNew(&inASBD, &outASBD, &conv)
        if st == noErr, let conv = conv {
            var bitrate: UInt32 = 160000
            _ = AudioConverterSetProperty(
                conv,
                kAudioConverterEncodeBitRate,
                UInt32(MemoryLayout<UInt32>.size),
                &bitrate
            )
            var brMode: UInt32 = kAudioCodecBitRateControlMode_Constant
            _ = AudioConverterSetProperty(
                conv,
                kAudioCodecPropertyBitRateControlMode,
                UInt32(MemoryLayout<UInt32>.size),
                &brMode
            )
            self.converter = conv
        }
    }

    deinit {
        if let conv = converter {
            AudioConverterDispose(conv)
        }
        outScratch.deinitialize(count: outScratchCap)
        outScratch.deallocate()
    }

    public func reset() {
        lock.lock()
        if let conv = converter {
            AudioConverterReset(conv)
        }
        lock.unlock()
    }

    /// Encodes 480 interleaved stereo Float32 frames (`960` floats) into `out200` (200 bytes).
    @discardableResult
    public func encode(pcm480: UnsafePointer<Float>, out200: UnsafeMutablePointer<UInt8>) -> Bool {
        lock.lock()
        defer { lock.unlock() }

        guard let conv = converter else {
            out200.initialize(repeating: 0, count: 200)
            return false
        }

        var state = InputState(pcmPtr: pcm480, frameCount: 480, consumed: false)
        var outPackets: UInt32 = 1
        var outDesc = AudioStreamPacketDescription()
        var abl = AudioBufferList(
            mNumberBuffers: 1,
            mBuffers: AudioBuffer(
                mNumberChannels: 2,
                mDataByteSize: UInt32(outScratchCap),
                mData: outScratch
            )
        )

        let status = withUnsafeMutablePointer(to: &state) { stPtr in
            AudioConverterFillComplexBuffer(
                conv,
                { _, ioNumberDataPackets, ioData, _, inUserData -> OSStatus in
                    guard let userData = inUserData else {
                        ioNumberDataPackets.pointee = 0
                        return 12345
                    }
                    let st = userData.assumingMemoryBound(to: InputState.self)
                    if st.pointee.consumed {
                        ioNumberDataPackets.pointee = 0
                        return 12345
                    }
                    st.pointee.consumed = true
                    ioNumberDataPackets.pointee = st.pointee.frameCount
                    ioData.pointee.mNumberBuffers = 1
                    ioData.pointee.mBuffers.mNumberChannels = 2
                    ioData.pointee.mBuffers.mDataByteSize = st.pointee.frameCount * 8
                    ioData.pointee.mBuffers.mData = UnsafeMutableRawPointer(mutating: st.pointee.pcmPtr)
                    return noErr
                },
                stPtr,
                &outPackets,
                &abl,
                &outDesc
            )
        }

        guard (status == noErr || status == 12345), outPackets > 0 else {
            out200.initialize(repeating: 0, count: 200)
            return false
        }

        let producedBytes = Int(outDesc.mDataByteSize > 0 ? outDesc.mDataByteSize : abl.mBuffers.mDataByteSize)
        let copyCount = min(200, producedBytes)
        out200.update(from: outScratch, count: copyCount)
        if copyCount < 200 {
            out200.advanced(by: copyCount).initialize(repeating: 0, count: 200 - copyCount)
        }
        return copyCount > 0
    }
}

/// Decodes incoming Bluetooth 48 kHz mono Opus frames (`TOC = 0xD4`) into Float32 PCM samples.
public final class OpusMicDecoder: @unchecked Sendable {
    private let lock = NSLock()
    private var converter: AudioConverterRef?
    private let inPacketDescPtr: UnsafeMutablePointer<AudioStreamPacketDescription>
    private let pcmScratch: UnsafeMutablePointer<Float>
    private let pcmScratchCap = 960

    private struct InputState {
        var opusPtr: UnsafePointer<UInt8>
        var opusLen: UInt32
        var consumed: Bool
        var descPtr: UnsafeMutablePointer<AudioStreamPacketDescription>
    }

    public init() {
        inPacketDescPtr = UnsafeMutablePointer<AudioStreamPacketDescription>.allocate(capacity: 1)
        inPacketDescPtr.initialize(to: AudioStreamPacketDescription())
        pcmScratch = UnsafeMutablePointer<Float>.allocate(capacity: pcmScratchCap)
        pcmScratch.initialize(repeating: 0, count: pcmScratchCap)

        var inASBD = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatOpus,
            mFormatFlags: 0,
            mBytesPerPacket: 0,
            mFramesPerPacket: 480,
            mBytesPerFrame: 0,
            mChannelsPerFrame: 1,
            mBitsPerChannel: 0,
            mReserved: 0
        )
        var outASBD = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: 1,
            mBitsPerChannel: 32,
            mReserved: 0
        )

        var conv: AudioConverterRef?
        if AudioConverterNew(&inASBD, &outASBD, &conv) == noErr {
            self.converter = conv
        }
    }

    deinit {
        if let conv = converter {
            AudioConverterDispose(conv)
        }
        inPacketDescPtr.deinitialize(count: 1)
        inPacketDescPtr.deallocate()
        pcmScratch.deinitialize(count: pcmScratchCap)
        pcmScratch.deallocate()
    }

    public func reset() {
        lock.lock()
        if let conv = converter {
            AudioConverterReset(conv)
        }
        lock.unlock()
    }

    public func decode(
        opusPtr: UnsafePointer<UInt8>,
        count: Int,
        outPcm: UnsafeMutablePointer<Float>,
        maxFrames: Int = 480
    ) -> Int {
        guard count > 0, maxFrames > 0 else { return 0 }
        lock.lock()
        defer { lock.unlock() }

        guard let conv = converter else { return 0 }

        inPacketDescPtr.pointee = AudioStreamPacketDescription(
            mStartOffset: 0,
            mVariableFramesInPacket: 0,
            mDataByteSize: UInt32(count)
        )
        var state = InputState(
            opusPtr: opusPtr,
            opusLen: UInt32(count),
            consumed: false,
            descPtr: inPacketDescPtr
        )

        let targetFrames = min(maxFrames, pcmScratchCap)
        var outFrames = UInt32(targetFrames)
        var abl = AudioBufferList(
            mNumberBuffers: 1,
            mBuffers: AudioBuffer(
                mNumberChannels: 1,
                mDataByteSize: UInt32(targetFrames * MemoryLayout<Float>.size),
                mData: pcmScratch
            )
        )

        let status = withUnsafeMutablePointer(to: &state) { stPtr in
            AudioConverterFillComplexBuffer(
                conv,
                { _, ioNumberDataPackets, ioData, outDataPacketDescription, inUserData -> OSStatus in
                    guard let userData = inUserData else {
                        ioNumberDataPackets.pointee = 0
                        return 12345
                    }
                    let st = userData.assumingMemoryBound(to: InputState.self)
                    if st.pointee.consumed {
                        ioNumberDataPackets.pointee = 0
                        return 12345
                    }
                    st.pointee.consumed = true
                    ioNumberDataPackets.pointee = 1
                    ioData.pointee.mNumberBuffers = 1
                    ioData.pointee.mBuffers.mNumberChannels = 1
                    ioData.pointee.mBuffers.mDataByteSize = st.pointee.opusLen
                    ioData.pointee.mBuffers.mData = UnsafeMutableRawPointer(mutating: st.pointee.opusPtr)
                    outDataPacketDescription?.pointee = st.pointee.descPtr
                    return noErr
                },
                stPtr,
                &outFrames,
                &abl,
                nil
            )
        }

        guard (status == noErr || status == 12345), outFrames > 0 else { return 0 }
        let decoded = min(Int(outFrames), maxFrames)
        for i in 0..<decoded {
            let s = pcmScratch[i]
            outPcm[i] = s.isFinite ? max(-1.0, min(1.0, s)) : 0
        }
        return decoded
    }
}

// MARK: - Low-Overhead Multi-Channel Float Ring Buffer

private final class InterleavedFloatRingBuffer: @unchecked Sendable {
    private let lockPtr: UnsafeMutablePointer<os_unfair_lock>
    private let storage: UnsafeMutablePointer<Float>
    private let capacityFrames: Int
    private let channels: Int
    private var readFrame = 0
    private var writeFrame = 0
    private var available = 0

    init(capacityFrames: Int, channels: Int) {
        self.capacityFrames = capacityFrames
        self.channels = channels
        self.lockPtr = UnsafeMutablePointer<os_unfair_lock>.allocate(capacity: 1)
        self.lockPtr.initialize(to: os_unfair_lock())
        let totalFloats = capacityFrames * channels
        self.storage = UnsafeMutablePointer<Float>.allocate(capacity: totalFloats)
        self.storage.initialize(repeating: 0, count: totalFloats)
    }

    deinit {
        lockPtr.deinitialize(count: 1)
        lockPtr.deallocate()
        storage.deinitialize(count: capacityFrames * channels)
        storage.deallocate()
    }

    var availableFrames: Int {
        os_unfair_lock_lock(lockPtr)
        let a = available
        os_unfair_lock_unlock(lockPtr)
        return a
    }

    func clear() {
        os_unfair_lock_lock(lockPtr)
        readFrame = 0
        writeFrame = 0
        available = 0
        os_unfair_lock_unlock(lockPtr)
    }

    func push(frames src: UnsafePointer<Float>, count: Int) {
        guard count > 0 else { return }
        os_unfair_lock_lock(lockPtr)
        defer { os_unfair_lock_unlock(lockPtr) }

        if count >= capacityFrames {
            let skip = count - capacityFrames
            let tailPtr = src.advanced(by: skip * channels)
            storage.update(from: tailPtr, count: capacityFrames * channels)
            readFrame = 0
            writeFrame = 0
            available = capacityFrames
            return
        }

        let overflow = (available + count) - capacityFrames
        if overflow > 0 {
            readFrame = (readFrame + overflow) % capacityFrames
            available -= overflow
        }

        let firstChunk = min(count, capacityFrames - writeFrame)
        storage.advanced(by: writeFrame * channels).update(from: src, count: firstChunk * channels)
        let remaining = count - firstChunk
        if remaining > 0 {
            storage.update(from: src.advanced(by: firstChunk * channels), count: remaining * channels)
        }
        writeFrame = (writeFrame + count) % capacityFrames
        available += count
    }

    @discardableResult
    func pop(into dest: UnsafeMutablePointer<Float>, count: Int) -> Int {
        guard count > 0 else { return 0 }
        os_unfair_lock_lock(lockPtr)
        defer { os_unfair_lock_unlock(lockPtr) }

        let toRead = min(count, available)
        if toRead > 0 {
            let firstChunk = min(toRead, capacityFrames - readFrame)
            dest.update(from: storage.advanced(by: readFrame * channels), count: firstChunk * channels)
            let remaining = toRead - firstChunk
            if remaining > 0 {
                dest.advanced(by: firstChunk * channels).update(from: storage, count: remaining * channels)
            }
            readFrame = (readFrame + toRead) % capacityFrames
            available -= toRead
        }
        if toRead < count {
            dest.advanced(by: toRead * channels).initialize(repeating: 0, count: (count - toRead) * channels)
        }
        return toRead
    }
}

// MARK: - Dual-Transport Low-Latency Audio & HD Haptics Engine

/// Manages:
/// 1) Native Apple `AudioToolbox` Opus speaker encoder (200B @ 10ms) & mono mic decoder (`0xD4`).
/// 2) Exact `mach_wait_until` Bluetooth streaming thread (`10.6667 ms` `0x32`/`0x36` or `21.3333 ms` `0x39`).
/// 3) Low-latency `AUHAL` USB-C 4-channel 48 kHz output (128 frames / ~2.6 ms) + USB mic capture.
/// 4) Optional Mac speaker mirror output, audio file loader (`AVAudioFile` + `AVAudioConverter`), and 10s mic recorder.
public final class AudioEngine: @unchecked Sendable {

    // MARK: - Render & Telemetry Callbacks

    /// Pulls 512 stereo 48kHz speaker frames (1024 floats), 512 stereo 48kHz haptic frames (1024 floats),
    /// and 32 stereo 3kHz Int8 BT haptic frames (64 Int8s).
    public var renderCallback: ((
        _ speaker512: UnsafeMutablePointer<Float>,
        _ haptic512: UnsafeMutablePointer<Float>,
        _ btHaptic64: UnsafeMutablePointer<Int8>
    ) -> Void)?

    public var onBtAudioPacketSent: ((_ totalPackets: UInt64, _ writeLatencyMs: Double) -> Void)?
    public var onMicMetrics: ((_ level: Float, _ scope64: [Float]) -> Void)?
    public var onBtMicFrameDecoded: ((_ totalFrames: UInt64) -> Void)?
    public var onClipPlaybackFinished: (() -> Void)?
    public var onRecordingAutoStopped: ((_ hasClip: Bool) -> Void)?

    // MARK: - Runtime Configuration (Thread-Safe)

    private let configLock = NSLock()
    private var _btTransportActive = false
    private var _btDoubleFrameMode = true
    private var _btBufferLength: UInt8 = 56
    private var _btStreamKeepWarm = true
    private var _mirrorToMacAudio = false
    private var _headphonesMode = false
    private var _speakerAudioEnabled = true
    private var _btMicDuplexEnabled = false

    public var btDoubleFrameMode: Bool {
        get { configLock.lock(); defer { configLock.unlock() }; return _btDoubleFrameMode }
        set { configLock.lock(); _btDoubleFrameMode = newValue; configLock.unlock() }
    }

    public var btBufferLength: UInt8 {
        get { configLock.lock(); defer { configLock.unlock() }; return _btBufferLength }
        set {
            let clamped = max(16, min(96, newValue))
            configLock.lock()
            _btBufferLength = clamped
            configLock.unlock()
        }
    }

    /// When true, keeps the Bluetooth `0x39`/`0x36` audio+haptics stream continuously warm
    /// without mid-stream `0x39`<->`0x32` mode switching or Opus resets, eliminating wake-up stutter.
    public var btStreamKeepWarm: Bool {
        get { configLock.lock(); defer { configLock.unlock() }; return _btStreamKeepWarm }
        set { configLock.lock(); _btStreamKeepWarm = newValue; configLock.unlock() }
    }

    public var mirrorToMacAudio: Bool {
        get { configLock.lock(); defer { configLock.unlock() }; return _mirrorToMacAudio }
        set {
            configLock.lock()
            let changed = (_mirrorToMacAudio != newValue)
            _mirrorToMacAudio = newValue
            configLock.unlock()
            if changed {
                audioLifecycleQueue.async { [weak self] in
                    self?.syncMacMirrorUnit()
                }
            }
        }
    }

    public func setTransportState(transport: UInt8) {
        let isBt = (transport == UInt8(DS_TRANSPORT_BLUETOOTH))
        configLock.lock()
        let wasBt = _btTransportActive
        _btTransportActive = isBt
        configLock.unlock()

        if isBt && !wasBt {
            opusEncoder.reset()
            opusMicDecoder.reset()
        }
        audioLifecycleQueue.async { [weak self] in
            self?.scanAudioDevices()
            self?.syncMacMirrorUnit()
        }
    }

    public func updateAudioRouting(outputMode: Int, headphonePlugged: Bool, speakerEnabled: Bool, btMicDuplex: Bool) {
        configLock.lock()
        _headphonesMode = (outputMode == 1) || (outputMode == 2 && headphonePlugged)
        _speakerAudioEnabled = speakerEnabled
        _btMicDuplexEnabled = btMicDuplex
        configLock.unlock()
    }

    // MARK: - Subsystems & Buffers

    private weak var hidBridge: HIDBridge?
    private let opusEncoder = OpusSpeakerEncoder()
    private let opusMicDecoder = OpusMicDecoder()
    private var btSincResampler: OpaquePointer? = ds_resampler_new()

    private let usb4ChRing = InterleavedFloatRingBuffer(capacityFrames: 8192, channels: 4)
    private let macMirrorRing = InterleavedFloatRingBuffer(capacityFrames: 8192, channels: 2)

    // Pre-allocated scratch buffers for USB AUHAL render callback (single-consumer on HAL thread)
    private let halSpk512 = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let halHap512 = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let halBtHap64 = UnsafeMutablePointer<Int8>.allocate(capacity: 64)
    private let halInterleaved4Ch = UnsafeMutablePointer<Float>.allocate(capacity: 2048)

    // Pre-allocated scratch buffers for Mac Mirror callback
    private let macSpk512 = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let macHap512 = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let macBtHap64 = UnsafeMutablePointer<Int8>.allocate(capacity: 64)

    // Pre-allocated scratch buffers for BT 10.6667ms thread
    private let btSpkA = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let btHapA = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let btBtHapA = UnsafeMutablePointer<Int8>.allocate(capacity: 64)
    private let btSpkB = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let btHapB = UnsafeMutablePointer<Float>.allocate(capacity: 1024)
    private let btBtHapB = UnsafeMutablePointer<Int8>.allocate(capacity: 64)
    private let btResamp480 = UnsafeMutablePointer<Float>.allocate(capacity: 960)
    private let btOpus400 = UnsafeMutablePointer<UInt8>.allocate(capacity: 400)
    private let btHap128 = UnsafeMutablePointer<Int8>.allocate(capacity: 128)

    // Pre-allocated scratch buffers for Mic decoding & USB input capture
    private let btMicPcmScratch = UnsafeMutablePointer<Float>.allocate(capacity: 960)
    private let usbMicRawScratch = UnsafeMutablePointer<Float>.allocate(capacity: 8192)
    private let usbMicMonoScratch = UnsafeMutablePointer<Float>.allocate(capacity: 4096)

    // CoreAudio AUHAL Units
    private let audioLifecycleQueue = DispatchQueue(label: "ds.audio.lifecycle", qos: .userInitiated)
    private var usbOutputUnit: AudioComponentInstance?
    private var usbOutputDeviceID: AudioDeviceID = 0
    private var usbInputUnit: AudioComponentInstance?
    private var usbInputDeviceID: AudioDeviceID = 0
    private var usbInputChannels: UInt32 = 1
    private var macMirrorUnit: AudioComponentInstance?
    private var deviceListenerInstalled = false
    private var deviceListenerAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDevices,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )

    // BT Streamer Thread
    private var btThread: Thread?
    private var btShouldStop = false
    private let btStopGroup = DispatchGroup()
    private var btPacketsSent: UInt64 = 0
    private var btMicPacketsDecoded: UInt64 = 0
    private var btStreamActivelyTransmitting = false

    // Audio File Player & Mic Recorder State
    private let mediaLock = NSLock()
    private var audioFileSamples: [Float] = [] // 48kHz stereo interleaved
    private var audioFileReadFrame = 0

    private var recordedClipSamples: [Float] = [] // 48kHz mono
    private let maxRecordedSamples = 48000 * 10 // 10 seconds max
    private var clipReadIndex = 0
    private var _isRecordingMic = false
    private var _isPlayingMicClip = false

    private var smoothedMicLevel: Float = 0
    private var micScopeRing = [Float](repeating: 0, count: 64)
    private var micScopeCursor = 0
    private var lastMicUiPushNs: UInt64 = 0

    public var isPlayingMicClip: Bool {
        mediaLock.lock()
        let v = _isPlayingMicClip
        mediaLock.unlock()
        return v
    }

    // MARK: - Init / Deinit

    public init(hidBridge: HIDBridge? = nil) {
        self.hidBridge = hidBridge
        halSpk512.initialize(repeating: 0, count: 1024)
        halHap512.initialize(repeating: 0, count: 1024)
        halBtHap64.initialize(repeating: 0, count: 64)
        halInterleaved4Ch.initialize(repeating: 0, count: 2048)

        macSpk512.initialize(repeating: 0, count: 1024)
        macHap512.initialize(repeating: 0, count: 1024)
        macBtHap64.initialize(repeating: 0, count: 64)

        btSpkA.initialize(repeating: 0, count: 1024)
        btHapA.initialize(repeating: 0, count: 1024)
        btBtHapA.initialize(repeating: 0, count: 64)
        btSpkB.initialize(repeating: 0, count: 1024)
        btHapB.initialize(repeating: 0, count: 1024)
        btBtHapB.initialize(repeating: 0, count: 64)
        btResamp480.initialize(repeating: 0, count: 960)
        btOpus400.initialize(repeating: 0, count: 400)
        btHap128.initialize(repeating: 0, count: 128)

        btMicPcmScratch.initialize(repeating: 0, count: 960)
        usbMicRawScratch.initialize(repeating: 0, count: 8192)
        usbMicMonoScratch.initialize(repeating: 0, count: 4096)
    }

    deinit {
        stop()
        if let r = btSincResampler {
            ds_resampler_free(r)
            btSincResampler = nil
        }

        halSpk512.deinitialize(count: 1024); halSpk512.deallocate()
        halHap512.deinitialize(count: 1024); halHap512.deallocate()
        halBtHap64.deinitialize(count: 64); halBtHap64.deallocate()
        halInterleaved4Ch.deinitialize(count: 2048); halInterleaved4Ch.deallocate()

        macSpk512.deinitialize(count: 1024); macSpk512.deallocate()
        macHap512.deinitialize(count: 1024); macHap512.deallocate()
        macBtHap64.deinitialize(count: 64); macBtHap64.deallocate()

        btSpkA.deinitialize(count: 1024); btSpkA.deallocate()
        btHapA.deinitialize(count: 1024); btHapA.deallocate()
        btBtHapA.deinitialize(count: 64); btBtHapA.deallocate()
        btSpkB.deinitialize(count: 1024); btSpkB.deallocate()
        btHapB.deinitialize(count: 1024); btHapB.deallocate()
        btBtHapB.deinitialize(count: 64); btBtHapB.deallocate()
        btResamp480.deinitialize(count: 960); btResamp480.deallocate()
        btOpus400.deinitialize(count: 400); btOpus400.deallocate()
        btHap128.deinitialize(count: 128); btHap128.deallocate()

        btMicPcmScratch.deinitialize(count: 960); btMicPcmScratch.deallocate()
        usbMicRawScratch.deinitialize(count: 8192); usbMicRawScratch.deallocate()
        usbMicMonoScratch.deinitialize(count: 4096); usbMicMonoScratch.deallocate()
    }

    public func attachBridge(_ bridge: HIDBridge) {
        self.hidBridge = bridge
    }

    // MARK: - Engine Lifecycle

    public func start() {
        installCoreAudioListener()
        audioLifecycleQueue.async { [weak self] in
            self?.scanAudioDevices()
            self?.syncMacMirrorUnit()
        }
        startBtStreamerThread()
    }

    public func stop() {
        removeCoreAudioListener()
        stopBtStreamerThread()
        audioLifecycleQueue.sync {
            teardownUsbOutputUnit()
            teardownUsbInputUnit()
            teardownMacMirrorUnit()
        }
    }

    // MARK: - Bluetooth Mic Duplex (0xD4 Opus)

    public func feedBtMicOpus(_ data: Data) {
        guard !data.isEmpty else { return }
        let decodedCount = data.withUnsafeBytes { raw -> Int in
            guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return 0 }
            return opusMicDecoder.decode(opusPtr: ptr, count: raw.count, outPcm: btMicPcmScratch, maxFrames: 960)
        }
        guard decodedCount > 0 else { return }

        processMicSamples(btMicPcmScratch, count: decodedCount)
        btMicPacketsDecoded &+= 1
        onBtMicFrameDecoded?(btMicPacketsDecoded)
    }

    // MARK: - Audio File Loading & Playback

    public func loadAudioFile(url: URL) throws -> String {
        let file = try AVAudioFile(forReading: url)
        let srcFormat = file.processingFormat
        guard let dstFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: 48000,
            channels: 2,
            interleaved: false
        ) else {
            throw NSError(domain: "DualSenseLab.Audio", code: -1, userInfo: [NSLocalizedDescriptionKey: "Cannot create 48kHz stereo format"])
        }

        var interleavedOut: [Float] = []
        let srcTotal = AVAudioFrameCount(max(1, file.length))
        let ratio = 48000.0 / max(1.0, srcFormat.sampleRate)
        interleavedOut.reserveCapacity(Int(Double(srcTotal) * ratio) * 2)

        if srcFormat.sampleRate == 48000 && srcFormat.channelCount == 2 && srcFormat.commonFormat == .pcmFormatFloat32 {
            let chunkFrames: AVAudioFrameCount = 4096
            guard let readBuf = AVAudioPCMBuffer(pcmFormat: srcFormat, frameCapacity: chunkFrames) else {
                throw NSError(domain: "DualSenseLab.Audio", code: -2, userInfo: [NSLocalizedDescriptionKey: "Buffer alloc failed"])
            }
            while file.framePosition < file.length {
                readBuf.frameLength = 0
                try file.read(into: readBuf)
                if readBuf.frameLength == 0 { break }
                if let chData = readBuf.floatChannelData {
                    let ch0 = chData[0]
                    let ch1 = chData[1]
                    let n = Int(readBuf.frameLength)
                    for i in 0..<n {
                        interleavedOut.append(ch0[i])
                        interleavedOut.append(ch1[i])
                    }
                }
            }
        } else {
            guard let converter = AVAudioConverter(from: srcFormat, to: dstFormat) else {
                throw NSError(domain: "DualSenseLab.Audio", code: -3, userInfo: [NSLocalizedDescriptionKey: "AVAudioConverter init failed"])
            }
            let srcChunk: AVAudioFrameCount = 4096
            let dstChunk = AVAudioFrameCount(Double(srcChunk) * ratio) + 64
            guard let srcBuf = AVAudioPCMBuffer(pcmFormat: srcFormat, frameCapacity: srcChunk),
                  let dstBuf = AVAudioPCMBuffer(pcmFormat: dstFormat, frameCapacity: dstChunk) else {
                throw NSError(domain: "DualSenseLab.Audio", code: -4, userInfo: [NSLocalizedDescriptionKey: "PCM buffer alloc failed"])
            }

            var reachedEof = false
            while true {
                dstBuf.frameLength = 0
                var convError: NSError?
                let status = converter.convert(to: dstBuf, error: &convError) { _, outStatus in
                    if reachedEof {
                        outStatus.pointee = .endOfStream
                        return nil
                    }
                    srcBuf.frameLength = 0
                    do {
                        try file.read(into: srcBuf)
                    } catch {
                        reachedEof = true
                        outStatus.pointee = .endOfStream
                        return nil
                    }
                    if srcBuf.frameLength == 0 {
                        reachedEof = true
                        outStatus.pointee = .endOfStream
                        return nil
                    }
                    outStatus.pointee = .haveData
                    return srcBuf
                }

                if let convError = convError {
                    throw convError
                }

                if dstBuf.frameLength > 0, let chData = dstBuf.floatChannelData {
                    let ch0 = chData[0]
                    let ch1 = chData[1]
                    let n = Int(dstBuf.frameLength)
                    for i in 0..<n {
                        interleavedOut.append(ch0[i])
                        interleavedOut.append(ch1[i])
                    }
                }

                if status == .endOfStream || status == .error {
                    break
                }
            }
        }

        mediaLock.lock()
        audioFileSamples = interleavedOut
        audioFileReadFrame = 0
        mediaLock.unlock()

        return url.lastPathComponent
    }

    public func resetAudioFilePosition() {
        mediaLock.lock()
        audioFileReadFrame = 0
        mediaLock.unlock()
    }

    /// Copies 512 stereo frames (`1024` floats) from the loaded audio file buffer with seamless looping.
    public func renderAudioFileBlock(into speaker512: UnsafeMutablePointer<Float>) {
        mediaLock.lock()
        defer { mediaLock.unlock() }

        let totalFrames = audioFileSamples.count / 2
        guard totalFrames > 0 else {
            speaker512.initialize(repeating: 0, count: 1024)
            return
        }

        var idx = audioFileReadFrame % totalFrames
        for i in 0..<512 {
            let base = idx * 2
            speaker512[i * 2] = audioFileSamples[base]
            speaker512[i * 2 + 1] = audioFileSamples[base + 1]
            idx += 1
            if idx >= totalFrames { idx = 0 }
        }
        audioFileReadFrame = idx
    }

    // MARK: - Mic Recording & Playback

    public func startMicRecording() {
        mediaLock.lock()
        recordedClipSamples.removeAll(keepingCapacity: true)
        clipReadIndex = 0
        _isPlayingMicClip = false
        _isRecordingMic = true
        mediaLock.unlock()
    }

    @discardableResult
    public func stopMicRecording() -> Bool {
        mediaLock.lock()
        _isRecordingMic = false
        let hasClip = !recordedClipSamples.isEmpty
        mediaLock.unlock()
        return hasClip
    }

    @discardableResult
    public func playRecordedClip() -> Bool {
        mediaLock.lock()
        let hasClip = !recordedClipSamples.isEmpty
        if hasClip {
            _isRecordingMic = false
            clipReadIndex = 0
            _isPlayingMicClip = true
        }
        mediaLock.unlock()
        return hasClip
    }

    public func stopRecordedClip() {
        mediaLock.lock()
        _isPlayingMicClip = false
        mediaLock.unlock()
    }

    /// Renders up to 512 mono samples (duplicated to stereo) from the recorded mic clip.
    /// Returns `true` if still playing, or `false` when the clip reaches its end.
    public func renderRecordedClipBlock(into speaker512: UnsafeMutablePointer<Float>) -> Bool {
        mediaLock.lock()
        guard _isPlayingMicClip, !recordedClipSamples.isEmpty else {
            _isPlayingMicClip = false
            mediaLock.unlock()
            speaker512.initialize(repeating: 0, count: 1024)
            return false
        }

        let total = recordedClipSamples.count
        var finished = false
        for i in 0..<512 {
            if clipReadIndex < total {
                let s = max(-1.0, min(1.0, recordedClipSamples[clipReadIndex] * 1.6))
                speaker512[i * 2] = s
                speaker512[i * 2 + 1] = s
                clipReadIndex += 1
            } else {
                speaker512[i * 2] = 0
                speaker512[i * 2 + 1] = 0
                finished = true
            }
        }
        if clipReadIndex >= total {
            finished = true
        }
        if finished {
            _isPlayingMicClip = false
        }
        mediaLock.unlock()

        if finished {
            onClipPlaybackFinished?()
        }
        return !finished
    }

    private func processMicSamples(_ ptr: UnsafePointer<Float>, count: Int) {
        guard count > 0 else { return }

        var sumSq: Float = 0
        for i in 0..<count {
            let s = ptr[i]
            sumSq += s * s
        }
        let rms = sqrt(sumSq / Float(count))
        let scaledLevel = min(1.0, rms * 4.5)

        var autoStopped = false
        var scopeSnapshot: [Float]? = nil
        var emitLevel: Float = 0

        mediaLock.lock()
        smoothedMicLevel = smoothedMicLevel * 0.7 + scaledLevel * 0.3
        emitLevel = smoothedMicLevel

        let stride = max(1, count / 16)
        var i = 0
        while i < count {
            micScopeRing[micScopeCursor] = ptr[i]
            micScopeCursor = (micScopeCursor + 1) % 64
            i += stride
        }

        if _isRecordingMic {
            let remaining = maxRecordedSamples - recordedClipSamples.count
            if remaining > 0 {
                let toAppend = min(remaining, count)
                for k in 0..<toAppend {
                    recordedClipSamples.append(ptr[k])
                }
            }
            if recordedClipSamples.count >= maxRecordedSamples {
                _isRecordingMic = false
                autoStopped = true
            }
        }

        let nowNs = DispatchTime.now().uptimeNanoseconds
        if nowNs &- lastMicUiPushNs >= 25_000_000 { // ~40 Hz mic meter/scope push
            lastMicUiPushNs = nowNs
            var ordered = [Float](repeating: 0, count: 64)
            for idx in 0..<64 {
                ordered[idx] = micScopeRing[(micScopeCursor + idx) % 64]
            }
            scopeSnapshot = ordered
        }
        mediaLock.unlock()

        if let scope = scopeSnapshot {
            onMicMetrics?(emitLevel, scope)
        }
        if autoStopped {
            onRecordingAutoStopped?(true)
        }
    }

    // MARK: - Bluetooth Real-Time 10.6667ms / 21.3333ms Streamer

    private func startBtStreamerThread() {
        btShouldStop = false
        btStopGroup.enter()
        let thread = Thread { [weak self] in
            self?.runBtStreamerLoop()
        }
        thread.name = "DualSense.BTAudioStreamer"
        thread.qualityOfService = .userInteractive
        btThread = thread
        thread.start()
    }

    private func stopBtStreamerThread() {
        btShouldStop = true
        if btThread != nil {
            _ = btStopGroup.wait(timeout: .now() + 1.0)
            btThread = nil
        }
    }

    private static func enableRealtimeThreadPolicy(periodTicks: UInt64, compTicks: UInt64, constraintTicks: UInt64) {
        var policy = thread_time_constraint_policy_data_t(
            period: UInt32(min(UInt64(UInt32.max), periodTicks)),
            computation: UInt32(min(UInt64(UInt32.max), compTicks)),
            constraint: UInt32(min(UInt64(UInt32.max), constraintTicks)),
            preemptible: 1
        )
        let count = mach_msg_type_number_t(
            MemoryLayout<thread_time_constraint_policy_data_t>.size / MemoryLayout<integer_t>.size
        )
        withUnsafeMutablePointer(to: &policy) { ptr in
            ptr.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { iptr in
                _ = thread_policy_set(
                    mach_thread_self(),
                    thread_policy_flavor_t(THREAD_TIME_CONSTRAINT_POLICY),
                    iptr,
                    count
                )
            }
        }
    }

    private func runBtStreamerLoop() {
        defer {
            hidBridge?.setBtAudioStreamingActive(false)
            btStopGroup.leave()
        }
        pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0)

        var tb = mach_timebase_info_data_t()
        mach_timebase_info(&tb)
        let ticksPerNs = Double(tb.denom) / Double(max(1, tb.numer))

        let singlePeriodTicks = UInt64(((512.0 / 48000.0) * 1_000_000_000.0 * ticksPerNs).rounded())
        let doublePeriodTicks = UInt64(((1024.0 / 48000.0) * 1_000_000_000.0 * ticksPerNs).rounded())
        // Engage macOS real-time time-constraint scheduling to eliminate ±4.6 ms timer coalescing jitter
        Self.enableRealtimeThreadPolicy(
            periodTicks: doublePeriodTicks,
            compTicks: UInt64((2_000_000.0 * ticksPerNs).rounded()),
            constraintTicks: UInt64((5_000_000.0 * ticksPerNs).rounded())
        )

        // Wake 2.0 ms before the BT transmit deadline to render DSP + polyphase sinc resample + Opus encode
        let preEncodeLeadTicks = UInt64((2_000_000.0 * ticksPerNs).rounded())
        // 16.0 ms prime spacing stays strictly <= 1 packet per macOS 15.625 ms (64 Hz) BT poll window,
        // cleanly ramping the DualSense jitter buffer to ~37-58 ms without triggering macOS HCI stalls.
        let primeSpacingTicks = UInt64((16_000_000.0 * ticksPerNs).rounded())
        let minSafeSpacingDoubleTicks = UInt64((16_000_000.0 * ticksPerNs).rounded())
        let minSafeSpacingSingleTicks = UInt64((9_000_000.0 * ticksPerNs).rounded())

        var pktCounter: UInt8 = 0
        var silentTicks = 0
        var speakerTailFrames = 0
        var nextDeadline: UInt64 = 0
        var wasDouble = true

        while !btShouldStop {
            configLock.lock()
            let btActive = _btTransportActive
            let doubleMode = _btDoubleFrameMode
            let btBufLen = _btBufferLength
            let keepWarm = _btStreamKeepWarm
            let headphones = _headphonesMode
            let spkEnabled = _speakerAudioEnabled
            let micDuplex = _btMicDuplexEnabled
            let mirrorMac = _mirrorToMacAudio
            configLock.unlock()

            guard btActive, let bridge = hidBridge, let render = renderCallback else {
                if btStreamActivelyTransmitting {
                    btStreamActivelyTransmitting = false
                    hidBridge?.setBtAudioStreamingActive(false)
                }
                nextDeadline = 0
                silentTicks = 0
                speakerTailFrames = 0
                Thread.sleep(forTimeInterval: 0.03)
                continue
            }

            let periodTicks = doubleMode ? doublePeriodTicks : singlePeriodTicks
            let now = mach_absolute_time()
            if nextDeadline == 0 || doubleMode != wasDouble || now > nextDeadline &+ periodTicks &* 4 {
                nextDeadline = now &+ periodTicks
                wasDouble = doubleMode
            }

            // Stage 1: Wait until (nextDeadline - 2.0 ms) so interactive SFX/haptics are captured fresh
            if nextDeadline > preEncodeLeadTicks {
                let wakeForEncode = nextDeadline &- preEncodeLeadTicks
                if mach_absolute_time() < wakeForEncode {
                    mach_wait_until(wakeForEncode)
                }
            }
            if btShouldStop { break }

            // Stage 2: Pull frame A (and B in double-frame mode) and measure activity
            render(btSpkA, btHapA, btBtHapA)
            if mirrorMac {
                macMirrorRing.push(frames: btSpkA, count: 512)
            }

            var spkPeak: Float = 0
            for i in 0..<1024 {
                let a = abs(btSpkA[i])
                if a > spkPeak { spkPeak = a }
            }
            var hapPeak: Int = 0
            for i in 0..<64 {
                let a = abs(Int(btBtHapA[i]))
                if a > hapPeak { hapPeak = a }
            }

            if doubleMode {
                render(btSpkB, btHapB, btBtHapB)
                if mirrorMac {
                    macMirrorRing.push(frames: btSpkB, count: 512)
                }
                for i in 0..<1024 {
                    let a = abs(btSpkB[i])
                    if a > spkPeak { spkPeak = a }
                }
                for i in 0..<64 {
                    let a = abs(Int(btBtHapB[i]))
                    if a > hapPeak { hapPeak = a }
                }
            }

            // Only pause BT audio TX when explicitly idle (!keepWarm && !micDuplex) for ~4 seconds
            let silenceThresholdTicks = doubleMode ? 188 : 375
            if !keepWarm && !micDuplex && spkPeak < 1e-4 && hapPeak == 0 {
                silentTicks += 1
                if silentTicks > silenceThresholdTicks {
                    if btStreamActivelyTransmitting {
                        btStreamActivelyTransmitting = false
                        bridge.setBtAudioStreamingActive(false)
                    }
                    speakerTailFrames = 0
                    nextDeadline &+= periodTicks
                    continue
                }
            } else {
                silentTicks = 0
            }

            let wakingFromIdle = !btStreamActivelyTransmitting
            btStreamActivelyTransmitting = true

            if keepWarm || spkPeak >= 1e-4 || micDuplex {
                speakerTailFrames = doubleMode ? 188 : 375
            } else if speakerTailFrames > 0 {
                speakerTailFrames -= 1
            }

            let sendSpeaker = (spkEnabled && (keepWarm || speakerTailFrames > 0)) || micDuplex

            // Stage 3: Cold-start priming ONCE when waking from true idle (never mid-stream!)
            // Ramps the DualSense internal ring buffer to ~37-58 ms using 3 silent 0x39 packets
            // spaced 16.0 ms apart (respecting macOS's 15.625 ms BT poll interval).
            if wakingFromIdle {
                bridge.setBtAudioStreamingActive(true)
                opusEncoder.reset()
                if let r = btSincResampler {
                    ds_resampler_reset(r)
                }
                if doubleMode && sendSpeaker {
                    btResamp480.initialize(repeating: 0, count: 960)
                    opusEncoder.encode(pcm480: btResamp480, out200: btOpus400)
                    opusEncoder.encode(pcm480: btResamp480, out200: btOpus400.advanced(by: 200))
                    btHap128.initialize(repeating: 0, count: 128)
                    var primeTarget = mach_absolute_time()
                    for primeIdx in 0..<3 {
                        if primeIdx > 0 && mach_absolute_time() < primeTarget {
                            mach_wait_until(primeTarget)
                        }
                        if btShouldStop { break }
                        let primeCounter = pktCounter
                        pktCounter &+= 2
                        _ = bridge.sendBtPacketWithSeq(
                            reportId: 0x39,
                            size: Int(DS_REPORT_BT_0x39_SIZE)
                        ) { seq, ptr in
                            ds_bt_build_audio_0x39(
                                seq, primeCounter, btBufLen, headphones, micDuplex, btHap128, btOpus400, ptr
                            )
                        }
                        primeTarget = mach_absolute_time() &+ primeSpacingTicks
                    }
                    nextDeadline = primeTarget
                } else {
                    nextDeadline = mach_absolute_time()
                }
            }
            if btShouldStop { break }

            // Stage 4: Pre-pack haptics & 16-tap polyphase sinc resample + Opus-encode BEFORE transmit deadline
            if doubleMode {
                btHap128.update(from: btBtHapA, count: 64)
                btHap128.advanced(by: 64).update(from: btBtHapB, count: 64)
                if sendSpeaker {
                    if let r = btSincResampler {
                        ds_resampler_process_512_to_480(r, btSpkA, btResamp480)
                    } else {
                        ds_resample_512_to_480_stereo(btSpkA, btResamp480)
                    }
                    opusEncoder.encode(pcm480: btResamp480, out200: btOpus400)

                    if let r = btSincResampler {
                        ds_resampler_process_512_to_480(r, btSpkB, btResamp480)
                    } else {
                        ds_resample_512_to_480_stereo(btSpkB, btResamp480)
                    }
                    opusEncoder.encode(pcm480: btResamp480, out200: btOpus400.advanced(by: 200))
                }
            } else if sendSpeaker {
                if let r = btSincResampler {
                    ds_resampler_process_512_to_480(r, btSpkA, btResamp480)
                } else {
                    ds_resample_512_to_480_stereo(btSpkA, btResamp480)
                }
                opusEncoder.encode(pcm480: btResamp480, out200: btOpus400)
            }

            // Stage 5: Sleep the remaining sub-millisecond fraction to fire right on deadline
            let slotStart = nextDeadline
            if mach_absolute_time() < slotStart {
                mach_wait_until(slotStart)
            }
            if btShouldStop { break }

            // Stage 6: Transmit! If any controller state (triggers/LEDs/rumble/keepalive) is pending,
            // piggyback it inside PS5-native 0x36 (0x90 0x3F) so separate 0x31 packets NEVER stall BT audio!
            let pendingState = bridge.takePendingBtStateForEmbed()
            let writeLatencyMs: Double

            if doubleMode {
                if let (rawStateSpec, completions) = pendingState {
                    var stateSpec = rawStateSpec
                    // Frame A embedded with 0x90 0x3F state in 0x36 (398B)
                    let ctrA = pktCounter
                    pktCounter &+= 1
                    var sentPreview: [UInt8] = []
                    let wA = bridge.sendBtPacketWithSeq(
                        reportId: 0x36,
                        size: Int(DS_REPORT_BT_0x36_SIZE)
                    ) { seq, ptr in
                        ds_bt_build_audio_0x36_with_state(
                            seq,
                            ctrA,
                            btBufLen,
                            headphones,
                            micDuplex,
                            &stateSpec,
                            btBtHapA,
                            sendSpeaker ? btOpus400 : nil,
                            ptr
                        )
                        if !completions.isEmpty {
                            sentPreview = Array(UnsafeBufferPointer(start: ptr, count: Int(DS_REPORT_BT_0x36_SIZE)))
                        }
                    }
                    if !completions.isEmpty && !sentPreview.isEmpty {
                        for cb in completions { cb(sentPreview) }
                    }

                    // Frame B cleanly spaced +10.6667 ms after Frame A
                    let frameBDeadline = slotStart &+ singlePeriodTicks
                    if mach_absolute_time() < frameBDeadline {
                        mach_wait_until(frameBDeadline)
                    }
                    if btShouldStop { break }

                    let ctrB = pktCounter
                    pktCounter &+= 1
                    let wB: Double
                    if sendSpeaker {
                        wB = bridge.sendBtPacketWithSeq(
                            reportId: 0x36,
                            size: Int(DS_REPORT_BT_0x36_SIZE)
                        ) { seq, ptr in
                            ds_bt_build_audio_0x36(
                                seq, ctrB, btBufLen, headphones, micDuplex, btBtHapB, btOpus400.advanced(by: 200), ptr
                            )
                        }
                    } else {
                        wB = bridge.sendBtPacketWithSeq(
                            reportId: 0x32,
                            size: Int(DS_REPORT_BT_0x32_SIZE)
                        ) { seq, ptr in
                            ds_bt_build_haptics_0x32(
                                seq, ctrB, btBufLen, micDuplex, btBtHapB, 64, ptr
                            )
                        }
                    }
                    writeLatencyMs = max(wA, wB)
                } else {
                    // Fast steady-state path: 1 single 0x39 packet (2 frames) every 21.3333 ms!
                    let counterSnap = pktCounter
                    pktCounter &+= 2
                    if sendSpeaker {
                        writeLatencyMs = bridge.sendBtPacketWithSeq(
                            reportId: 0x39,
                            size: Int(DS_REPORT_BT_0x39_SIZE)
                        ) { seq, ptr in
                            ds_bt_build_audio_0x39(
                                seq, counterSnap, btBufLen, headphones, micDuplex, btHap128, btOpus400, ptr
                            )
                        }
                    } else {
                        writeLatencyMs = bridge.sendBtPacketWithSeq(
                            reportId: 0x32,
                            size: Int(DS_REPORT_BT_0x32_SIZE)
                        ) { seq, ptr in
                            ds_bt_build_haptics_0x32(
                                seq, counterSnap, btBufLen, micDuplex, btHap128, 128, ptr
                            )
                        }
                    }
                }
            } else {
                let counterSnap = pktCounter
                pktCounter &+= 1
                if let (rawStateSpec, completions) = pendingState {
                    var stateSpec = rawStateSpec
                    var sentPreview: [UInt8] = []
                    writeLatencyMs = bridge.sendBtPacketWithSeq(
                        reportId: 0x36,
                        size: Int(DS_REPORT_BT_0x36_SIZE)
                    ) { seq, ptr in
                        ds_bt_build_audio_0x36_with_state(
                            seq,
                            counterSnap,
                            btBufLen,
                            headphones,
                            micDuplex,
                            &stateSpec,
                            btBtHapA,
                            sendSpeaker ? btOpus400 : nil,
                            ptr
                        )
                        if !completions.isEmpty {
                            sentPreview = Array(UnsafeBufferPointer(start: ptr, count: Int(DS_REPORT_BT_0x36_SIZE)))
                        }
                    }
                    if !completions.isEmpty && !sentPreview.isEmpty {
                        for cb in completions { cb(sentPreview) }
                    }
                } else if sendSpeaker {
                    writeLatencyMs = bridge.sendBtPacketWithSeq(
                        reportId: 0x36,
                        size: Int(DS_REPORT_BT_0x36_SIZE)
                    ) { seq, ptr in
                        ds_bt_build_audio_0x36(
                            seq, counterSnap, btBufLen, headphones, micDuplex, btBtHapA, btOpus400, ptr
                        )
                    }
                } else {
                    writeLatencyMs = bridge.sendBtPacketWithSeq(
                        reportId: 0x32,
                        size: Int(DS_REPORT_BT_0x32_SIZE)
                    ) { seq, ptr in
                        ds_bt_build_haptics_0x32(
                            seq, counterSnap, btBufLen, micDuplex, btBtHapA, 64, ptr
                        )
                    }
                }
            }

            // Stage 7: Burst-free deadline advancement (skip late ticks rather than firing back-to-back bursts!)
            let nowAfter = mach_absolute_time()
            nextDeadline = slotStart &+ periodTicks
            let minSafe = doubleMode ? minSafeSpacingDoubleTicks : minSafeSpacingSingleTicks
            if nowAfter &+ minSafe > nextDeadline {
                nextDeadline = nowAfter &+ minSafe
            }

            btPacketsSent &+= 1
            onBtAudioPacketSent?(btPacketsSent, writeLatencyMs)
        }
    }

    // MARK: - CoreAudio USB Device Discovery & AUHAL Management

    private func installCoreAudioListener() {
        guard !deviceListenerInstalled else { return }
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        let st = AudioObjectAddPropertyListener(
            AudioObjectID(kAudioObjectSystemObject),
            &deviceListenerAddr,
            { _, _, _, clientData -> OSStatus in
                guard let clientData = clientData else { return noErr }
                let engine = Unmanaged<AudioEngine>.fromOpaque(clientData).takeUnretainedValue()
                engine.audioLifecycleQueue.asyncAfter(deadline: .now() + 0.15) {
                    engine.scanAudioDevices()
                    engine.syncMacMirrorUnit()
                }
                return noErr
            },
            selfPtr
        )
        if st == noErr {
            deviceListenerInstalled = true
        }
    }

    private func removeCoreAudioListener() {
        guard deviceListenerInstalled else { return }
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        _ = AudioObjectRemovePropertyListener(
            AudioObjectID(kAudioObjectSystemObject),
            &deviceListenerAddr,
            { _, _, _, clientData -> OSStatus in
                guard let clientData = clientData else { return noErr }
                let engine = Unmanaged<AudioEngine>.fromOpaque(clientData).takeUnretainedValue()
                engine.audioLifecycleQueue.asyncAfter(deadline: .now() + 0.15) {
                    engine.scanAudioDevices()
                    engine.syncMacMirrorUnit()
                }
                return noErr
            },
            selfPtr
        )
        deviceListenerInstalled = false
    }

    private func scanAudioDevices() {
        let allDevices = Self.listCoreAudioDevices()
        var bestOut: AudioDeviceID = 0
        var bestIn: AudioDeviceID = 0

        for devID in allDevices {
            let name = (Self.deviceName(devID) ?? "").lowercased()
            let matchesDualSense = name.contains("dualsense") || name.contains("wireless controller")
            guard matchesDualSense else { continue }

            let outCh = Self.deviceChannelCount(devID, scope: kAudioObjectPropertyScopeOutput)
            let inCh = Self.deviceChannelCount(devID, scope: kAudioObjectPropertyScopeInput)
            if outCh >= 4 && bestOut == 0 {
                bestOut = devID
            }
            if inCh >= 1 && bestIn == 0 {
                bestIn = devID
            }
        }

        if bestOut != usbOutputDeviceID {
            teardownUsbOutputUnit()
            if bestOut != 0 {
                setupUsbOutputUnit(deviceID: bestOut)
            }
        }

        if bestIn != usbInputDeviceID {
            teardownUsbInputUnit()
            if bestIn != 0 {
                setupUsbInputUnit(deviceID: bestIn)
            }
        }
    }

    private func setupUsbOutputUnit(deviceID: AudioDeviceID) {
        var desc = AudioComponentDescription(
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_HALOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        guard let comp = AudioComponentFindNext(nil, &desc) else { return }
        var unit: AudioComponentInstance?
        guard AudioComponentInstanceNew(comp, &unit) == noErr, let unit = unit else { return }

        var devID = deviceID
        var status = AudioUnitSetProperty(
            unit,
            kAudioOutputUnitProperty_CurrentDevice,
            kAudioUnitScope_Global,
            0,
            &devID,
            UInt32(MemoryLayout<AudioDeviceID>.size)
        )
        guard status == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        // Request low-latency 128-frame (~2.67 ms) buffer on DualSense 4ch USB audio device
        var bufferFrames: UInt32 = 128
        var bufAddr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyBufferFrameSize,
            mScope: kAudioObjectPropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        )
        _ = AudioObjectSetPropertyData(
            deviceID,
            &bufAddr,
            0,
            nil,
            UInt32(MemoryLayout<UInt32>.size),
            &bufferFrames
        )

        var nominalRate: Float64 = 48000.0
        var rateAddr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyNominalSampleRate,
            mScope: kAudioObjectPropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        )
        _ = AudioObjectSetPropertyData(
            deviceID,
            &rateAddr,
            0,
            nil,
            UInt32(MemoryLayout<Float64>.size),
            &nominalRate
        )

        var asbd = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 16,
            mFramesPerPacket: 1,
            mBytesPerFrame: 16,
            mChannelsPerFrame: 4,
            mBitsPerChannel: 32,
            mReserved: 0
        )
        status = AudioUnitSetProperty(
            unit,
            kAudioUnitProperty_StreamFormat,
            kAudioUnitScope_Input,
            0,
            &asbd,
            UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        )
        guard status == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        var cbStruct = AURenderCallbackStruct(
            inputProc: { inRefCon, _, _, _, inNumberFrames, ioData -> OSStatus in
                guard let ioData = ioData else { return noErr }
                let engine = Unmanaged<AudioEngine>.fromOpaque(inRefCon).takeUnretainedValue()
                return engine.handleUsbOutputRender(frameCount: Int(inNumberFrames), ioData: ioData)
            },
            inputProcRefCon: Unmanaged.passUnretained(self).toOpaque()
        )
        status = AudioUnitSetProperty(
            unit,
            kAudioUnitProperty_SetRenderCallback,
            kAudioUnitScope_Input,
            0,
            &cbStruct,
            UInt32(MemoryLayout<AURenderCallbackStruct>.size)
        )
        guard status == noErr,
              AudioUnitInitialize(unit) == noErr,
              AudioOutputUnitStart(unit) == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        usb4ChRing.clear()
        usbOutputUnit = unit
        usbOutputDeviceID = deviceID
    }

    private func teardownUsbOutputUnit() {
        if let unit = usbOutputUnit {
            AudioOutputUnitStop(unit)
            AudioUnitUninitialize(unit)
            AudioComponentInstanceDispose(unit)
            usbOutputUnit = nil
        }
        usbOutputDeviceID = 0
        usb4ChRing.clear()
    }

    private func handleUsbOutputRender(frameCount: Int, ioData: UnsafeMutablePointer<AudioBufferList>) -> OSStatus {
        guard frameCount > 0 else { return noErr }

        configLock.lock()
        let mirrorMac = _mirrorToMacAudio
        configLock.unlock()

        while usb4ChRing.availableFrames < frameCount {
            if let render = renderCallback {
                render(halSpk512, halHap512, halBtHap64)
            } else {
                halSpk512.initialize(repeating: 0, count: 1024)
                halHap512.initialize(repeating: 0, count: 1024)
            }

            if mirrorMac {
                macMirrorRing.push(frames: halSpk512, count: 512)
            }

            // Zero-alloc interleave into 4-channel USB PCM: [spkL, spkR, hapL, hapR]
            for i in 0..<512 {
                let s = i * 2
                let d = i * 4
                halInterleaved4Ch[d] = halSpk512[s]
                halInterleaved4Ch[d + 1] = halSpk512[s + 1]
                halInterleaved4Ch[d + 2] = halHap512[s]
                halInterleaved4Ch[d + 3] = halHap512[s + 1]
            }
            usb4ChRing.push(frames: halInterleaved4Ch, count: 512)
        }

        if let dst = ioData.pointee.mBuffers.mData?.assumingMemoryBound(to: Float.self) {
            usb4ChRing.pop(into: dst, count: frameCount)
            ioData.pointee.mBuffers.mDataByteSize = UInt32(frameCount * 16)
        }
        return noErr
    }

    private func setupUsbInputUnit(deviceID: AudioDeviceID) {
        var desc = AudioComponentDescription(
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_HALOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        guard let comp = AudioComponentFindNext(nil, &desc) else { return }
        var unit: AudioComponentInstance?
        guard AudioComponentInstanceNew(comp, &unit) == noErr, let unit = unit else { return }

        var enableIn: UInt32 = 1
        var disableOut: UInt32 = 0
        _ = AudioUnitSetProperty(unit, kAudioOutputUnitProperty_EnableIO, kAudioUnitScope_Input, 1, &enableIn, 4)
        _ = AudioUnitSetProperty(unit, kAudioOutputUnitProperty_EnableIO, kAudioUnitScope_Output, 0, &disableOut, 4)

        var devID = deviceID
        guard AudioUnitSetProperty(unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &devID, 4) == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        var bufferFrames: UInt32 = 256
        var bufAddr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyBufferFrameSize,
            mScope: kAudioObjectPropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain
        )
        _ = AudioObjectSetPropertyData(deviceID, &bufAddr, 0, nil, 4, &bufferFrames)

        // Try 1ch mono Float32 48kHz first; fallback to 2ch if device requires stereo
        var chosenChannels: UInt32 = 1
        var asbd = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: 1,
            mBitsPerChannel: 32,
            mReserved: 0
        )
        if AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &asbd, UInt32(MemoryLayout<AudioStreamBasicDescription>.size)) != noErr {
            chosenChannels = 2
            asbd.mChannelsPerFrame = 2
            asbd.mBytesPerFrame = 8
            asbd.mBytesPerPacket = 8
            guard AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &asbd, UInt32(MemoryLayout<AudioStreamBasicDescription>.size)) == noErr else {
                AudioComponentInstanceDispose(unit)
                return
            }
        }
        usbInputChannels = chosenChannels

        var cbStruct = AURenderCallbackStruct(
            inputProc: { inRefCon, ioActionFlags, inTimeStamp, inBusNumber, inNumberFrames, _ -> OSStatus in
                let engine = Unmanaged<AudioEngine>.fromOpaque(inRefCon).takeUnretainedValue()
                return engine.handleUsbInputCapture(
                    ioActionFlags: ioActionFlags,
                    timeStamp: inTimeStamp,
                    bus: inBusNumber,
                    frameCount: inNumberFrames
                )
            },
            inputProcRefCon: Unmanaged.passUnretained(self).toOpaque()
        )
        guard AudioUnitSetProperty(unit, kAudioOutputUnitProperty_SetInputCallback, kAudioUnitScope_Global, 0, &cbStruct, UInt32(MemoryLayout<AURenderCallbackStruct>.size)) == noErr,
              AudioUnitInitialize(unit) == noErr,
              AudioOutputUnitStart(unit) == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        usbInputUnit = unit
        usbInputDeviceID = deviceID
    }

    private func teardownUsbInputUnit() {
        if let unit = usbInputUnit {
            AudioOutputUnitStop(unit)
            AudioUnitUninitialize(unit)
            AudioComponentInstanceDispose(unit)
            usbInputUnit = nil
        }
        usbInputDeviceID = 0
    }

    private func handleUsbInputCapture(
        ioActionFlags: UnsafeMutablePointer<AudioUnitRenderActionFlags>,
        timeStamp: UnsafePointer<AudioTimeStamp>,
        bus: UInt32,
        frameCount: UInt32
    ) -> OSStatus {
        guard let unit = usbInputUnit else { return noErr }
        let frames = min(Int(frameCount), 4096)
        guard frames > 0 else { return noErr }

        let ch = Int(usbInputChannels)
        var abl = AudioBufferList(
            mNumberBuffers: 1,
            mBuffers: AudioBuffer(
                mNumberChannels: usbInputChannels,
                mDataByteSize: UInt32(frames * ch * MemoryLayout<Float>.size),
                mData: usbMicRawScratch
            )
        )
        let st = AudioUnitRender(unit, ioActionFlags, timeStamp, bus, UInt32(frames), &abl)
        guard st == noErr else { return st }

        if ch == 1 {
            processMicSamples(usbMicRawScratch, count: frames)
        } else {
            for i in 0..<frames {
                usbMicMonoScratch[i] = 0.5 * (usbMicRawScratch[i * ch] + usbMicRawScratch[i * ch + 1])
            }
            processMicSamples(usbMicMonoScratch, count: frames)
        }
        return noErr
    }

    // MARK: - Optional Mac Speakers Fallback Mirror Output

    private func syncMacMirrorUnit() {
        configLock.lock()
        let shouldEnable = _mirrorToMacAudio
        configLock.unlock()

        if shouldEnable && macMirrorUnit == nil {
            setupMacMirrorUnit()
        } else if !shouldEnable && macMirrorUnit != nil {
            teardownMacMirrorUnit()
        }
    }

    private func setupMacMirrorUnit() {
        var desc = AudioComponentDescription(
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_DefaultOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        guard let comp = AudioComponentFindNext(nil, &desc) else { return }
        var unit: AudioComponentInstance?
        guard AudioComponentInstanceNew(comp, &unit) == noErr, let unit = unit else { return }

        var asbd = AudioStreamBasicDescription(
            mSampleRate: 48000,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 8,
            mFramesPerPacket: 1,
            mBytesPerFrame: 8,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 32,
            mReserved: 0
        )
        guard AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, 0, &asbd, UInt32(MemoryLayout<AudioStreamBasicDescription>.size)) == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        var cbStruct = AURenderCallbackStruct(
            inputProc: { inRefCon, _, _, _, inNumberFrames, ioData -> OSStatus in
                guard let ioData = ioData else { return noErr }
                let engine = Unmanaged<AudioEngine>.fromOpaque(inRefCon).takeUnretainedValue()
                return engine.handleMacMirrorRender(frameCount: Int(inNumberFrames), ioData: ioData)
            },
            inputProcRefCon: Unmanaged.passUnretained(self).toOpaque()
        )
        guard AudioUnitSetProperty(unit, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &cbStruct, UInt32(MemoryLayout<AURenderCallbackStruct>.size)) == noErr,
              AudioUnitInitialize(unit) == noErr,
              AudioOutputUnitStart(unit) == noErr else {
            AudioComponentInstanceDispose(unit)
            return
        }

        macMirrorRing.clear()
        macMirrorUnit = unit
    }

    private func teardownMacMirrorUnit() {
        if let unit = macMirrorUnit {
            AudioOutputUnitStop(unit)
            AudioUnitUninitialize(unit)
            AudioComponentInstanceDispose(unit)
            macMirrorUnit = nil
        }
        macMirrorRing.clear()
    }

    private func handleMacMirrorRender(frameCount: Int, ioData: UnsafeMutablePointer<AudioBufferList>) -> OSStatus {
        guard frameCount > 0 else { return noErr }

        configLock.lock()
        let btActive = _btTransportActive
        configLock.unlock()

        let fedExternally = (usbOutputUnit != nil) || (btActive && btStreamActivelyTransmitting)
        if !fedExternally {
            while macMirrorRing.availableFrames < frameCount {
                if let render = renderCallback {
                    render(macSpk512, macHap512, macBtHap64)
                } else {
                    macSpk512.initialize(repeating: 0, count: 1024)
                }
                macMirrorRing.push(frames: macSpk512, count: 512)
            }
        }

        if let dst = ioData.pointee.mBuffers.mData?.assumingMemoryBound(to: Float.self) {
            macMirrorRing.pop(into: dst, count: frameCount)
            for i in 0..<(frameCount * 2) {
                dst[i] *= 0.45 // Gentle Mac monitor headroom
            }
            ioData.pointee.mBuffers.mDataByteSize = UInt32(frameCount * 8)
        }
        return noErr
    }

    // MARK: - CoreAudio Property Queries

    private static func listCoreAudioDevices() -> [AudioDeviceID] {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size) == noErr,
              size > 0 else { return [] }
        let count = Int(size) / MemoryLayout<AudioDeviceID>.size
        var ids = [AudioDeviceID](repeating: 0, count: count)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size, &ids) == noErr else {
            return []
        }
        return ids
    }

    private static func deviceName(_ id: AudioDeviceID) -> String? {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioObjectPropertyName,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var cfName: CFString = "" as CFString
        var size = UInt32(MemoryLayout<CFString>.size)
        let st = withUnsafeMutablePointer(to: &cfName) { ptr in
            AudioObjectGetPropertyData(id, &addr, 0, nil, &size, ptr)
        }
        guard st == noErr else { return nil }
        return cfName as String
    }

    private static func deviceChannelCount(_ id: AudioDeviceID, scope: AudioObjectPropertyScope) -> Int {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyStreamConfiguration,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMain
        )
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(id, &addr, 0, nil, &size) == noErr, size > 0 else { return 0 }
        let rawBuf = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { rawBuf.deallocate() }
        guard AudioObjectGetPropertyData(id, &addr, 0, nil, &size, rawBuf) == noErr else { return 0 }
        let listPtr = rawBuf.assumingMemoryBound(to: AudioBufferList.self)
        let abl = UnsafeMutableAudioBufferListPointer(listPtr)
        return abl.reduce(0) { $0 + Int($1.mNumberChannels) }
    }
}
