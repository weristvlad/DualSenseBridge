// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "DualSenseLab",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "DualSenseLab", targets: ["DualSenseLab"])
    ],
    targets: [
        .systemLibrary(
            name: "CDualSenseCore",
            path: "Sources/CDualSenseCore"
        ),
        .executableTarget(
            name: "DualSenseLab",
            dependencies: ["CDualSenseCore"],
            path: "Sources/DualSenseLab",
            linkerSettings: [
                .unsafeFlags(["-L../../target/release", "-ldualsense_core"]),
                .linkedFramework("IOKit"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("SceneKit"),
                .linkedFramework("Metal"),
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("QuartzCore"),
            ]
        )
    ]
)
