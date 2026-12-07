import Foundation
import SwiftUI
import CDualSenseCore

/// Active navigation section in DualSenseLab.
public enum LabTab: String, CaseIterable, Identifiable {
    case showcase3D = "3D Controller"
    case games = "Games Arcade"
    case triggerScenarios = "Trigger Scenarios"
    case triggerLab = "Trigger Lab (All Modes)"
    case hapticsLab = "HD Haptics & Rumble"
    case audioLab = "Audio & Mic System"
    case lightingLab = "Lighting & LEDs"
    case hardwareLab = "Hardware & RE Lab"

    public var id: String { rawValue }

    public var icon: String {
        switch self {
        case .showcase3D: return "cube.transparent.fill"
        case .games: return "arcade.stick.console.fill"
        case .triggerScenarios: return "bolt.horizontal.circle.fill"
        case .triggerLab: return "slider.horizontal.3"
        case .hapticsLab: return "waveform.path.ecg"
        case .audioLab: return "speaker.wave.3.fill"
        case .lightingLab: return "lightbulb.led.wide.fill"
        case .hardwareLab: return "cpu.fill"
        }
    }
}

/// Playable showcase games inside the Games Arcade tab.
public enum ArcadeGame: String, CaseIterable, Identifiable {
    case marbles = "Marbles Chamber"
    case airHockey = "Touchpad Air Hockey"
    case starfighter = "Gyro Starfighter"
    case safecracker = "Vault Safecracker"
    case fishing = "Deep Sea Reel"
    case beatForge = "Beat Forge Rhythm"

    public var id: String { rawValue }

    public var icon: String {
        switch self {
        case .marbles: return "circle.hexagongrid.fill"
        case .airHockey: return "hockey.puck.fill"
        case .starfighter: return "sparkles"
        case .safecracker: return "lock.rotation"
        case .fishing: return "fish.fill"
        case .beatForge: return "music.quarternote.3"
        }
    }

    public var featuresBadge: String {
        switch self {
        case .marbles: return "6-DOF IMU • Stereo HD Haptics • Modal Speaker"
        case .airHockey: return "2-Finger Touchpad • Stereo Bounces • Turbo Triggers"
        case .starfighter: return "Gyro Aim • 0x25 Weapon & 0x22 Bow • RGB Shields"
        case .safecracker: return "Touchpad Dial • 10-Zone R2 Detents • Tumbler SFX"
        case .fishing: return "IMU Cast • Dynamic R2 Tension • Water Haptics"
        case .beatForge: return "Face Buttons • Touchpad Scratch • L2/R2 Bass • Player LEDs"
        }
    }
}

/// Active audio/haptics synthesis source feeding the low-latency 10.667ms pipeline.
public enum ActiveAudioSource: String, CaseIterable, Identifiable {
    case idle = "Idle"
    case marbles = "Marbles Physics"
    case triggerShowcase = "Trigger Showcase SFX"
    case hapticsSynth = "Haptics Synthesizer"
    case audioFile = "Audio File + Subwoofer"
    case testTone = "Speaker Test Tone"

    public var id: String { rawValue }
}

/// Physical marble material presets.
public enum MarbleMaterial: UInt8, CaseIterable, Identifiable {
    case steel = 0
    case glass = 1
    case tungsten = 2
    case wood = 3

    public var id: UInt8 { rawValue }

    public var label: String {
        switch self {
        case .steel: return "Steel Bearings"
        case .glass: return "Glass Marbles"
        case .tungsten: return "Heavy Tungsten"
        case .wood: return "Hollow Wood"
        }
    }

    public var color: Color {
        switch self {
        case .steel: return Color(red: 0.78, green: 0.84, blue: 0.92)
        case .glass: return Color(red: 0.35, green: 0.85, blue: 1.0)
        case .tungsten: return Color(red: 0.45, green: 0.46, blue: 0.52)
        case .wood: return Color(red: 0.82, green: 0.56, blue: 0.32)
        }
    }
}

/// Interactive Trigger Showcase scenarios (Armory + 2 extra scenarios: Supercar & Safecracker).
public enum TriggerScenario: String, CaseIterable, Identifiable {
    case armory = "Tactile Armory"
    case supercar = "Supercar Cockpit"
    case safecracker = "Vault Safecracker"

    public var id: String { rawValue }

    public var icon: String {
        switch self {
        case .armory: return "scope"
        case .supercar: return "car.side.fill"
        case .safecracker: return "lock.rotation"
        }
    }
}

/// Weapons available in the Tactile Armory scenario.
public enum ArmoryWeapon: String, CaseIterable, Identifiable {
    case pistol = "9mm Pistol"
    case shotgun = "Pump Shotgun"
    case smg = "Gatling / SMG"
    case bow = "Compound Bow"

    public var id: String { rawValue }

    public var subtitle: String {
        switch self {
        case .pistol: return "0x25 Crisp wall & sear break + sharp kick"
        case .shotgun: return "0x25 Heavy two-stage break + boom recoil"
        case .smg: return "0x27 Machine cycling + rapid-fire recoil"
        case .bow: return "0x22 Draw tension + snap-back & twang"
        }
    }
}

/// Touchpad drawing stroke point.
public struct TouchTrailPoint: Identifiable {
    public let id = UUID()
    public let x: CGFloat // 0..1920
    public let y: CGFloat // 0..1080
    public let finger: Int
    public let timestamp: Double

    public init(x: CGFloat, y: CGFloat, finger: Int, timestamp: Double) {
        self.x = x
        self.y = y
        self.finger = finger
        self.timestamp = timestamp
    }
}

/// Snapshot of live telemetry optimized for 120 FPS SwiftUI & SceneKit updates.
public struct LiveTelemetry {
    public var connected: Bool = false
    public var transport: UInt8 = UInt8(DS_TRANSPORT_UNKNOWN)
    public var productName: String = "No DualSense Connected"
    public var isEdge: Bool = false

    public var input: DsInputState = DsInputState()
    public var imu: DsImuOutput = DsImuOutput()
    public var marbles: DsMarbleSnapshot = DsMarbleSnapshot()

    public var pollRateHz: Double = 0.0
    public var rttMs: Double = 0.0
    public var btWriteLatencyMs: Double = 0.0
    public var crcOkCount: UInt64 = 0
    public var crcFailCount: UInt64 = 0
    public var droppedSeqCount: UInt64 = 0
    public var keepAlivePings: UInt64 = 0
    public var btAudioPacketsSent: UInt64 = 0
    public var btMicPacketsReceived: UInt64 = 0

    // Live audio/haptics level meters (0..1)
    public var hapticLevelL: Float = 0
    public var hapticLevelR: Float = 0
    public var speakerLevel: Float = 0
    public var micLevel: Float = 0
    public var hapticScopeL: [Float] = Array(repeating: 0, count: 64)
    public var hapticScopeR: [Float] = Array(repeating: 0, count: 64)
    public var micScope: [Float] = Array(repeating: 0, count: 64)

    // Raw hex inspection
    public var lastRawInput: [UInt8] = []
    public var prevRawInput: [UInt8] = []
    public var lastRawOutput: [UInt8] = []

    public init() {}

    public var transportName: String {
        switch Int32(transport) {
        case DS_TRANSPORT_USB: return "USB-C Wired"
        case DS_TRANSPORT_BLUETOOTH: return "Bluetooth"
        default: return "Disconnected"
        }
    }

    public var chargingDescription: String {
        switch input.charging_state {
        case 0x0: return "On Battery"
        case 0x1: return "Charging"
        case 0x2: return "Fully Charged"
        case 0xA: return "Voltage/Temp Range"
        case 0xB: return "Temp Error"
        case 0xF: return "Charge Error"
        default: return "Unknown"
        }
    }

    public func isPressed(_ bit: UInt32) -> Bool {
        (input.buttons & bit) != 0
    }
}

/// Safe lock-free-friendly visual state read by SceneKit at 120 FPS directly from HID/Physics.
/// Conforms to `Equatable` by pointer identity so SwiftUI's AttributeGraph NEVER walks
/// its lock-protected mutable fields from the main thread without acquiring `lock`.
public final class HighSpeedVisualState: Equatable, @unchecked Sendable {
    public static func == (lhs: HighSpeedVisualState, rhs: HighSpeedVisualState) -> Bool {
        lhs === rhs
    }

    private let lock = NSLock()
    public var input: DsInputState = DsInputState()
    public var imu: DsImuOutput = DsImuOutput()
    public var marbles: DsMarbleSnapshot = DsMarbleSnapshot()
    public var lightbarRGB: (UInt8, UInt8, UInt8) = (0, 140, 255)
    public var playerLeds: UInt8 = 0x04
    public var muteLedMode: UInt8 = 0
    public var showMarbleChamber: Bool = true
    public var followImuOrientation: Bool = true
    public var l2TensionGlow: Float = 0
    public var r2TensionGlow: Float = 0
    public var touchTrails: [[CGPoint]] = []
    public var activeStroke0: [CGPoint] = []
    public var activeStroke1: [CGPoint] = []
    public var touchDirtyVersion: UInt64 = 0

    public init() {}

    public func withLock<T>(_ body: (HighSpeedVisualState) -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body(self)
    }
}

/// Helper to format a 6-byte big-endian MAC address tuple.
public func formatMac(_ m: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8)) -> String {
    String(format: "%02X:%02X:%02X:%02X:%02X:%02X", m.0, m.1, m.2, m.3, m.4, m.5)
}

public func formatFwVersion(_ v: UInt32) -> String {
    let major = (v >> 24) & 0xFF
    let minor = (v >> 16) & 0xFF
    let build = v & 0xFFFF
    return String(format: "%u.%02u.%04u (0x%08X)", major, minor, build, v)
}

public func cStringFromTuple<T>(_ tuple: T) -> String {
    withUnsafeBytes(of: tuple) { raw in
        let bytes = raw.prefix { $0 != 0 }
        return String(bytes: bytes, encoding: .utf8) ?? ""
    }
}
