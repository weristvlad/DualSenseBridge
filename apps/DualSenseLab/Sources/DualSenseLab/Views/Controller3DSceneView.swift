import AppKit
import CDualSenseCore
import QuartzCore
import SceneKit
import SwiftUI
import simd

/// 120 FPS interactive photorealistic PBR 3D Sony DualSense controller & integrated glass marble chamber.
/// Loads `dualsense.glb` via `GLBSceneLoader` and reads `HighSpeedVisualState` directly inside
/// `SCNSceneRendererDelegate.renderer(_:updateAtTime:)` so SwiftUI never re-renders per frame.
public struct Controller3DSceneView: NSViewRepresentable, Equatable {
    public let visualState: HighSpeedVisualState
    public var cameraResetTrigger: Int
    public var allowsOrbit: Bool

    nonisolated public static func == (lhs: Controller3DSceneView, rhs: Controller3DSceneView) -> Bool {
        lhs.visualState === rhs.visualState &&
            lhs.cameraResetTrigger == rhs.cameraResetTrigger &&
            lhs.allowsOrbit == rhs.allowsOrbit
    }

    public init(
        visualState: HighSpeedVisualState,
        cameraResetTrigger: Int = 0,
        allowsOrbit: Bool = true
    ) {
        self.visualState = visualState
        self.cameraResetTrigger = cameraResetTrigger
        self.allowsOrbit = allowsOrbit
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(visualState: visualState)
    }

    public func makeNSView(context: Context) -> SCNView {
        let scnView = SCNView(frame: .zero)
        scnView.scene = context.coordinator.scene
        scnView.pointOfView = context.coordinator.heroCameraNode
        scnView.delegate = context.coordinator

        scnView.rendersContinuously = true
        scnView.preferredFramesPerSecond = 120
        scnView.antialiasingMode = .multisampling4X
        scnView.allowsCameraControl = allowsOrbit
        scnView.autoenablesDefaultLighting = false
        scnView.backgroundColor = NSColor(srgbRed: 0.02, green: 0.025, blue: 0.045, alpha: 1.0)

        configureCameraController(scnView)
        context.coordinator.lastCameraResetTrigger = cameraResetTrigger
        return scnView
    }

    public func updateNSView(_ scnView: SCNView, context: Context) {
        if context.coordinator.visualState !== visualState {
            context.coordinator.visualState = visualState
        }
        if scnView.allowsCameraControl != allowsOrbit {
            scnView.allowsCameraControl = allowsOrbit
            configureCameraController(scnView)
        }
        if context.coordinator.lastCameraResetTrigger != cameraResetTrigger {
            context.coordinator.lastCameraResetTrigger = cameraResetTrigger
            context.coordinator.resetCamera(in: scnView, allowsOrbit: allowsOrbit)
        }
    }

    private func configureCameraController(_ scnView: SCNView) {
        let controller = scnView.defaultCameraController
        controller.interactionMode = .orbitTurntable
        controller.inertiaEnabled = true
        controller.inertiaFriction = 0.08
        controller.automaticTarget = false
        controller.target = SCNVector3(0, 0.08, 0.0)
    }

    // MARK: - SceneKit Coordinator (Lock-Minimal 120 FPS Renderer)

    public final class Coordinator: NSObject, SCNSceneRendererDelegate, @unchecked Sendable {
        public var visualState: HighSpeedVisualState
        public var lastCameraResetTrigger: Int = 0

        public let scene = SCNScene()
        public let heroCameraNode = SCNNode()

        // Studio camera framing
        private let heroCamPos = SCNVector3(0, 4.95, 7.10)
        private let heroCamTarget = SCNVector3(0, 0.08, 0.0)
        private var heroCamTransform = SCNMatrix4Identity

        // Controller root & orientation rig:
        // `controllerRig` lives in IMU world coordinates (+X right, +Y up, +Z toward user),
        // while `modelMountNode` rotates the +Z-front GLB (-90 deg around X) to sit flat on desk at identity.
        private let controllerRig = SCNNode()
        private let modelMountNode = SCNNode()
        private let heroRestQuat = simd_quatf(angle: 0.28, axis: SIMD3<Float>(1, 0, 0))
        private var currentQuat = simd_quatf(angle: 0.28, axis: SIMD3<Float>(1, 0, 0))

        // Touchpad group + flush curved 512x288 ink overlay
        private let touchpadGroupNode = SCNNode()
        private let touchpadScreenMat = SCNMaterial()
        private let touchTexW = 512
        private let touchTexH = 288
        private var touchDiffuseCtx: CGContext?
        private var touchEmissionCtx: CGContext?
        private var lastTouchDirtyVersion: UInt64 = .max
        private var lastTouchPulseUpdate: TimeInterval = 0

        // RGB Lightbar + dynamic bounce light
        private var lightbarMats: [SCNMaterial] = []
        private let lightbarBounceLight = SCNLight()
        private var lastLightbarRGB: (UInt8, UInt8, UInt8) = (255, 255, 255)

        // 5 Player indicator micro-LED bars
        private var playerLedMats: [SCNMaterial] = []
        private var lastPlayerLeds: UInt8 = 0xFF

        // Mic Mute button & LED
        private let muteGroupNode = SCNNode()
        private var muteButtonMats: [SCNMaterial] = []

        // PS, Create, Options buttons
        private let psGroupNode = SCNNode()
        private var psLogoMats: [SCNMaterial] = []

        private let createGroupNode = SCNNode()
        private var createButtonMats: [SCNMaterial] = []

        private let optionsGroupNode = SCNNode()
        private var optionsButtonMats: [SCNMaterial] = []

        // 4 Face Buttons (Triangle, Circle, Cross, Square)
        private struct FaceButtonRig {
            let bit: UInt32
            let groupNode: SCNNode
            let capMats: [SCNMaterial]
            let decalMats: [SCNMaterial]
            let glowColor: NSColor
        }
        private var faceButtons: [FaceButtonRig] = []

        // 8-Way D-Pad (0: Up, 1: Right, 2: Down, 3: Left)
        private let dpadHubCenter = SIMD3<Float>(-1.644, 0.729, 0.62)
        private let dpadHubNode = SCNNode()
        private struct DpadArmRig {
            let armNode: SCNNode
            let materials: [SCNMaterial]
        }
        private var dpadArms: [DpadArmRig] = []

        // Analog Sticks
        private struct StickRig {
            let pivotNode: SCNNode
            let plungeNode: SCNNode
            let ringMats: [SCNMaterial]
        }
        private var leftStick: StickRig?
        private var rightStick: StickRig?

        // Bumpers (L1 / R1) & Adaptive Triggers (L2 / R2)
        private let l1GroupNode = SCNNode()
        private var l1Mats: [SCNMaterial] = []
        private let r1GroupNode = SCNNode()
        private var r1Mats: [SCNMaterial] = []

        private let l2PivotNode = SCNNode()
        private var l2Mats: [SCNMaterial] = []
        private let r2PivotNode = SCNNode()
        private var r2Mats: [SCNMaterial] = []

        // Integrated 3D Glass Marble Chamber (mounted in +Z-front GLB space at z = +1.12)
        private let marbleChamberNode = SCNNode()
        private let chamberScale: CGFloat = 1.0
        private let chamberHalfW: CGFloat = 1.0
        private let chamberHalfH: CGFloat = 0.72
        private var marbleNodes: [SCNNode] = []
        private var marbleMaterials: [SCNMaterial] = []
        private var currentMarbleMaterialId: UInt8 = 255
        private let leftWallMat = SCNMaterial()
        private let rightWallMat = SCNMaterial()
        private var woodMarbleTexture: NSImage?

        // Cached colors to avoid per-frame allocations
        private let ledOffColor = NSColor.black
        private let ledWhiteColor = NSColor(srgbRed: 1.4, green: 1.55, blue: 1.75, alpha: 1.0)
        private let cyanActiveGlow = NSColor(srgbRed: 0.0, green: 1.35, blue: 1.75, alpha: 1.0)
        private let psGlowColor = NSColor(srgbRed: 0.45, green: 1.05, blue: 1.85, alpha: 1.0)
        private let trigFreeColor = NSColor(srgbRed: 0.12, green: 0.68, blue: 1.45, alpha: 1.0)
        private let trigResistColor = NSColor(srgbRed: 1.65, green: 0.92, blue: 0.08, alpha: 1.0)
        private let trigHeavyColor = NSColor(srgbRed: 1.85, green: 0.14, blue: 0.22, alpha: 1.0)
        private let sparkGoldColor = NSColor(srgbRed: 1.8, green: 1.15, blue: 0.35, alpha: 1.0)
        private let sparkCyanColor = NSColor(srgbRed: 0.2, green: 1.5, blue: 1.9, alpha: 1.0)

        public init(visualState: HighSpeedVisualState) {
            self.visualState = visualState
            super.init()
            setupTextures()
            setupStudioEnvironment()
            setupCamera()
            buildControllerRig()
            buildMarbleChamber()
            renderTouchpadTextures(
                trails: [],
                stroke0: [],
                stroke1: [],
                t0: DsTouchPoint(),
                t1: DsTouchPoint(),
                time: 0
            )
        }

        @MainActor
        public func resetCamera(in scnView: SCNView, allowsOrbit: Bool) {
            scnView.allowsCameraControl = false
            scnView.defaultCameraController.stopInertia()
            scnView.defaultCameraController.automaticTarget = false
            scnView.defaultCameraController.target = heroCamTarget
            scnView.pointOfView = heroCameraNode

            SCNTransaction.begin()
            SCNTransaction.animationDuration = 0.42
            SCNTransaction.animationTimingFunction = CAMediaTimingFunction(name: .easeOut)
            heroCameraNode.transform = heroCamTransform
            SCNTransaction.commit()

            scnView.allowsCameraControl = allowsOrbit
            scnView.defaultCameraController.target = heroCamTarget
        }

        // MARK: - Studio Backdrop, Reflection Map & Lighting

        private func setupStudioEnvironment() {
            scene.background.contents = makeBackdropGradientImage(width: 512, height: 512)
            scene.lightingEnvironment.contents = makeStudioReflectionMap(width: 1024, height: 512)
            scene.lightingEnvironment.intensity = 1.35

            // Key studio directional light (upper front-left)
            let keyLightNode = SCNNode()
            let keyLight = SCNLight()
            keyLight.type = .directional
            keyLight.color = NSColor(srgbRed: 0.98, green: 0.99, blue: 1.0, alpha: 1.0)
            keyLight.intensity = 920
            keyLight.castsShadow = true
            keyLight.shadowSampleCount = 8
            keyLight.shadowRadius = 4.0
            keyLight.shadowColor = NSColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.45)
            keyLightNode.light = keyLight
            keyLightNode.position = SCNVector3(-3.5, 6.5, 5.5)
            keyLightNode.look(at: SCNVector3(0, 0, 0))
            scene.rootNode.addChildNode(keyLightNode)

            // Soft front-right fill light so sculpted dark triggers/faceplate show subtle shading & normal detail
            let fillLightNode = SCNNode()
            let fillLight = SCNLight()
            fillLight.type = .directional
            fillLight.color = NSColor(srgbRed: 0.85, green: 0.91, blue: 1.0, alpha: 1.0)
            fillLight.intensity = 380
            fillLightNode.light = fillLight
            fillLightNode.position = SCNVector3(3.8, 3.0, 5.5)
            fillLightNode.look(at: SCNVector3(0, 0, 0))
            scene.rootNode.addChildNode(fillLightNode)

            // Cool cyan back-left rim light
            let rimLeftNode = SCNNode()
            let rimLeft = SCNLight()
            rimLeft.type = .directional
            rimLeft.color = NSColor(srgbRed: 0.22, green: 0.78, blue: 1.0, alpha: 1.0)
            rimLeft.intensity = 560
            rimLeftNode.light = rimLeft
            rimLeftNode.position = SCNVector3(-5.5, 2.8, -5.5)
            rimLeftNode.look(at: SCNVector3(0, 0, 0))
            scene.rootNode.addChildNode(rimLeftNode)

            // Electric indigo back-right rim light
            let rimRightNode = SCNNode()
            let rimRight = SCNLight()
            rimRight.type = .directional
            rimRight.color = NSColor(srgbRed: 0.42, green: 0.48, blue: 1.0, alpha: 1.0)
            rimRight.intensity = 460
            rimRightNode.light = rimRight
            rimRightNode.position = SCNVector3(5.5, 2.4, -5.5)
            rimRightNode.look(at: SCNVector3(0, 0, 0))
            scene.rootNode.addChildNode(rimRightNode)

            // Soft ambient fill
            let ambientNode = SCNNode()
            let ambient = SCNLight()
            ambient.type = .ambient
            ambient.color = NSColor(srgbRed: 0.16, green: 0.20, blue: 0.30, alpha: 1.0)
            ambient.intensity = 250
            ambientNode.light = ambient
            scene.rootNode.addChildNode(ambientNode)

            // Subtle holographic turntable ring far below so full 360 IMU rotation never clips
            let ringGeo = SCNTorus(ringRadius: 3.15, pipeRadius: 0.014)
            let ringMat = SCNMaterial()
            ringMat.lightingModel = .physicallyBased
            ringMat.diffuse.contents = NSColor(srgbRed: 0.05, green: 0.12, blue: 0.22, alpha: 0.45)
            ringMat.emission.contents = NSColor(srgbRed: 0.08, green: 0.45, blue: 0.85, alpha: 0.35)
            ringGeo.materials = [ringMat]
            let ringNode = SCNNode(geometry: ringGeo)
            ringNode.position = SCNVector3(0, -2.45, 0)
            scene.rootNode.addChildNode(ringNode)
        }

        private func setupCamera() {
            let camera = SCNCamera()
            camera.fieldOfView = 38
            camera.zNear = 0.1
            camera.zFar = 80
            camera.wantsHDR = true
            camera.bloomIntensity = 0.55
            camera.bloomThreshold = 0.85
            camera.bloomBlurRadius = 9.0
            camera.wantsExposureAdaptation = false
            camera.exposureOffset = 0.0

            heroCameraNode.camera = camera
            heroCameraNode.position = heroCamPos
            heroCameraNode.look(at: heroCamTarget)
            heroCamTransform = heroCameraNode.transform
            scene.rootNode.addChildNode(heroCameraNode)
        }

        private func setupTextures() {
            let colorSpace = CGColorSpaceCreateDeviceRGB()
            let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
            touchDiffuseCtx = CGContext(
                data: nil,
                width: touchTexW,
                height: touchTexH,
                bitsPerComponent: 8,
                bytesPerRow: touchTexW * 4,
                space: colorSpace,
                bitmapInfo: bitmapInfo
            )
            touchEmissionCtx = CGContext(
                data: nil,
                width: touchTexW,
                height: touchTexH,
                bitsPerComponent: 8,
                bytesPerRow: touchTexW * 4,
                space: colorSpace,
                bitmapInfo: bitmapInfo
            )
            woodMarbleTexture = makeWoodGrainImage(size: 192)
        }

        // MARK: - GLB Loading & Interactive Control Rigging

        private func buildControllerRig() {
            controllerRig.position = SCNVector3(0, 0, 0)
            controllerRig.simdOrientation = currentQuat
            scene.rootNode.addChildNode(controllerRig)

            // Rotate +Z-front GLB (-90 deg around X) to match flat-on-desk IMU frame (+Y up, -Z triggers, +Z grips)
            modelMountNode.simdOrientation = simd_quatf(angle: -.pi / 2, axis: SIMD3<Float>(1, 0, 0))
            controllerRig.addChildNode(modelMountNode)

            do {
                let loaded = try GLBSceneLoader.loadDualSense()
                modelMountNode.addChildNode(loaded.rootNode)
                rigLoadedDualSense(loaded)
            } catch {
                NSLog("DualSenseLab Warning: failed to load dualsense.glb (\(error.localizedDescription)); using minimal fallback body.")
                buildFallbackControllerBody()
            }
        }

        private func rigLoadedDualSense(_ loaded: LoadedGLBScene) {
            let nodes = loaded.nodesByName

            // 1. Touchpad group + flush curved Ink Overlay
            modelMountNode.addChildNode(touchpadGroupNode)
            reparentNode(nodes["touchpad__surface__Object_10_2"], under: touchpadGroupNode)
            reparentNode(nodes["touchpad__inner__Object_10_3"], under: touchpadGroupNode)

            touchpadScreenMat.lightingModel = .physicallyBased
            touchpadScreenMat.roughness.contents = NSNumber(value: 0.18)
            touchpadScreenMat.metalness.contents = NSNumber(value: 0.02)
            touchpadScreenMat.isDoubleSided = false
            touchpadScreenMat.blendMode = .alpha
            touchpadScreenMat.transparencyMode = .aOne
            touchpadScreenMat.writesToDepthBuffer = false
            touchpadScreenMat.readsFromDepthBuffer = true
            touchpadScreenMat.emission.intensity = 1.45

            if let overlayGeo = loaded.touchpadInkOverlayGeometry {
                overlayGeo.materials = [touchpadScreenMat]
                let overlayNode = SCNNode(geometry: overlayGeo)
                overlayNode.name = "touchpad-ink-overlay"
                touchpadGroupNode.addChildNode(overlayNode)
            }

            // 2. RGB Lightbar + dynamic bounce light
            if let surroundNode = nodes["lights__touchpad-surround__Object_46_0"],
               let mats = surroundNode.geometry?.materials {
                for mat in mats {
                    mat.emission.intensity = 1.65
                }
                lightbarMats = mats
            }
            lightbarBounceLight.type = .omni
            lightbarBounceLight.intensity = 220
            lightbarBounceLight.attenuationStartDistance = 0.25
            lightbarBounceLight.attenuationEndDistance = 3.2
            lightbarBounceLight.attenuationFalloffExponent = 2.0
            let bounceNode = SCNNode()
            bounceNode.light = lightbarBounceLight
            bounceNode.position = SCNVector3(0, 1.06, 1.15)
            modelMountNode.addChildNode(bounceNode)

            // 3. 5 individual crisp white micro-LED bars aligned on lights__player-indicator__Object_47_0
            if let indicatorNode = nodes["lights__player-indicator__Object_47_0"],
               let mats = indicatorNode.geometry?.materials {
                for mat in mats {
                    mat.emission.contents = ledOffColor
                }
            }
            let ledXPositions: [CGFloat] = [-0.36, -0.18, 0.0, 0.18, 0.36]
            playerLedMats.removeAll()
            for xPos in ledXPositions {
                let ledMat = SCNMaterial()
                ledMat.lightingModel = .physicallyBased
                ledMat.diffuse.contents = NSColor(srgbRed: 0.16, green: 0.18, blue: 0.22, alpha: 1.0)
                ledMat.roughness.contents = NSNumber(value: 0.15)
                ledMat.emission.contents = ledOffColor
                ledMat.emission.intensity = 1.6

                let ledGeo = SCNBox(width: 0.105, height: 0.022, length: 0.014, chamferRadius: 0.005)
                ledGeo.materials = [ledMat]
                let ledNode = SCNNode(geometry: ledGeo)
                ledNode.position = SCNVector3(xPos, 0.527, 0.790)
                modelMountNode.addChildNode(ledNode)
                playerLedMats.append(ledMat)
            }

            // 4. Analog Sticks under ball-joint pivots (-0.834, -0.003, +0.58) and (+0.836, -0.003, +0.58)
            leftStick = rigStick(
                pivot: SIMD3<Float>(-0.834, -0.003, 0.58),
                meshNode: nodes["left-stick__head-and-shaft__Object_16_0"],
                ringNode: nodes["left-stick-well-ring-decal__Object_63_0"]
            )
            rightStick = rigStick(
                pivot: SIMD3<Float>(0.836, -0.003, 0.58),
                meshNode: nodes["right-stick__head-and-shaft__Object_16_1"],
                ringNode: nodes["right-stick-well-ring-decal__Object_63_1"]
            )

            // 5. L2 / R2 Triggers under hinge pivots (±1.616, +1.64, +0.02)
            l2Mats = rigTrigger(
                pivotNode: l2PivotNode,
                pivot: SIMD3<Float>(-1.616, 1.64, 0.02),
                meshNode: nodes["l2__trigger__Object_59_0"]
            )
            r2Mats = rigTrigger(
                pivotNode: r2PivotNode,
                pivot: SIMD3<Float>(1.616, 1.64, 0.02),
                meshNode: nodes["r2__trigger__Object_59_1"]
            )

            // 6. L1 / R1 Bumpers
            modelMountNode.addChildNode(l1GroupNode)
            reparentNode(nodes["l1__bumper__Object_59_2"], under: l1GroupNode)
            l1Mats = materialsOf(nodes["l1__bumper__Object_59_2"], emissionIntensity: 1.45)

            modelMountNode.addChildNode(r1GroupNode)
            reparentNode(nodes["r1__bumper__Object_59_3"], under: r1GroupNode)
            r1Mats = materialsOf(nodes["r1__bumper__Object_59_3"], emissionIntensity: 1.45)

            // 7. 4 Face Buttons (Triangle, Circle, Cross, Square)
            let faceDefs: [(bit: UInt32, cap: String, decal: String, color: NSColor)] = [
                (UInt32(DS_BTN_TRIANGLE), "triangle__cap__Object_66_0", "triangle__symbol-decal__Object_53_0", NSColor(srgbRed: 0.133, green: 0.898, blue: 0.659, alpha: 1.0)),
                (UInt32(DS_BTN_CIRCLE), "circle__cap__Object_72_0", "circle__symbol-decal__Object_53_3", NSColor(srgbRed: 1.0, green: 0.294, blue: 0.431, alpha: 1.0)),
                (UInt32(DS_BTN_CROSS), "cross__cap__Object_70_0", "cross__symbol-decal__Object_53_2", NSColor(srgbRed: 0.290, green: 0.620, blue: 1.0, alpha: 1.0)),
                (UInt32(DS_BTN_SQUARE), "square__cap__Object_68_0", "square__symbol-decal__Object_53_1", NSColor(srgbRed: 0.878, green: 0.400, blue: 1.0, alpha: 1.0)),
            ]
            faceButtons.removeAll()
            for def in faceDefs {
                let group = SCNNode()
                modelMountNode.addChildNode(group)
                let capNode = nodes[def.cap]
                let decalNode = nodes[def.decal]
                reparentNode(capNode, under: group)
                reparentNode(decalNode, under: group)

                // Crystal clear acrylic outer cap over printed symbol decal (matches physical DualSense buttons)
                let capMats = materialsOf(capNode, emissionIntensity: 0.65)
                for mat in capMats {
                    mat.roughness.contents = NSNumber(value: 0.08)
                    mat.metalness.contents = NSNumber(value: 0.04)
                    mat.clearCoat.contents = NSNumber(value: 1.0)
                    mat.clearCoatRoughness.contents = NSNumber(value: 0.04)
                    mat.transparency = 0.30
                    mat.writesToDepthBuffer = false
                }
                let decalMats = materialsOf(decalNode, emissionIntensity: 1.70)

                faceButtons.append(
                    FaceButtonRig(
                        bit: def.bit,
                        groupNode: group,
                        capMats: capMats,
                        decalMats: decalMats,
                        glowColor: def.color
                    )
                )
            }

            // 8. 8-Way D-Pad (Up, Right, Down, Left)
            dpadHubNode.simdPosition = dpadHubCenter
            modelMountNode.addChildNode(dpadHubNode)

            let dpadPartLists: [[String]] = [
                ["up__cap__Object_74_0", "up__body__Object_76_0", "up__stem__Object_78_0"],
                ["right__cap__Object_80_0", "right__body__Object_82_0", "right__stem__Object_84_0"],
                ["down__cap__Object_86_0", "down__body__Object_88_0", "down__stem__Object_90_0"],
                ["left__cap__Object_92_0", "left__body__Object_94_0", "left__stem__Object_96_0", "left__symbol-decal__Object_57_0", "left__symbol-decal-overlay__Object_98_0"],
            ]
            dpadArms.removeAll()
            for partNames in dpadPartLists {
                let armNode = SCNNode()
                dpadHubNode.addChildNode(armNode)
                var armMats: [SCNMaterial] = []
                for name in partNames {
                    guard let part = nodes[name] else { continue }
                    reparentNode(part, under: armNode, shiftBy: -dpadHubCenter)
                    if name.contains("__cap__") {
                        let mats = materialsOf(part, emissionIntensity: 1.30)
                        for mat in mats {
                            mat.roughness.contents = NSNumber(value: 0.14)
                            mat.clearCoat.contents = NSNumber(value: 0.85)
                            mat.clearCoatRoughness.contents = NSNumber(value: 0.08)
                        }
                        armMats.append(contentsOf: mats)
                    } else if name.contains("__body__") || name.contains("symbol-decal") {
                        armMats.append(contentsOf: materialsOf(part, emissionIntensity: 1.25))
                    }
                }
                dpadArms.append(DpadArmRig(armNode: armNode, materials: armMats))
            }

            // 9. System Buttons (Create, Options, PS Logo + Base, Mic Mute)
            modelMountNode.addChildNode(createGroupNode)
            reparentNode(nodes["create__button__Object_51_1"], under: createGroupNode)
            createButtonMats = materialsOf(nodes["create__button__Object_51_1"], emissionIntensity: 1.5)

            modelMountNode.addChildNode(optionsGroupNode)
            reparentNode(nodes["options__button__Object_51_0"], under: optionsGroupNode)
            optionsButtonMats = materialsOf(nodes["options__button__Object_51_0"], emissionIntensity: 1.5)

            modelMountNode.addChildNode(psGroupNode)
            psLogoMats.removeAll()
            for name in ["ps__logo__Object_44_0", "ps__logo__Object_44_1", "ps__logo__Object_44_2"] {
                reparentNode(nodes[name], under: psGroupNode)
                psLogoMats.append(contentsOf: materialsOf(nodes[name], emissionIntensity: 1.55))
            }
            reparentNode(nodes["ps__button-base__Object_61_0"], under: psGroupNode)

            modelMountNode.addChildNode(muteGroupNode)
            reparentNode(nodes["mute__button__Object_49_0"], under: muteGroupNode)
            muteButtonMats = materialsOf(nodes["mute__button__Object_49_0"], emissionIntensity: 1.6)
        }

        private func rigStick(pivot: SIMD3<Float>, meshNode: SCNNode?, ringNode: SCNNode?) -> StickRig {
            let pivotNode = SCNNode()
            pivotNode.simdPosition = pivot
            modelMountNode.addChildNode(pivotNode)

            let plungeNode = SCNNode()
            pivotNode.addChildNode(plungeNode)

            reparentNode(meshNode, under: plungeNode, shiftBy: -pivot)
            let ringMats = materialsOf(ringNode, emissionIntensity: 1.5)
            return StickRig(pivotNode: pivotNode, plungeNode: plungeNode, ringMats: ringMats)
        }

        private func rigTrigger(pivotNode: SCNNode, pivot: SIMD3<Float>, meshNode: SCNNode?) -> [SCNMaterial] {
            pivotNode.simdPosition = pivot
            modelMountNode.addChildNode(pivotNode)
            reparentNode(meshNode, under: pivotNode, shiftBy: -pivot)
            return materialsOf(meshNode, emissionIntensity: 0.0)
        }

        private func reparentNode(_ node: SCNNode?, under parent: SCNNode, shiftBy offset: SIMD3<Float> = .zero) {
            guard let node else { return }
            node.removeFromParentNode()
            if offset != .zero {
                node.simdPosition += offset
            }
            parent.addChildNode(node)
        }

        private func materialsOf(_ node: SCNNode?, emissionIntensity: CGFloat) -> [SCNMaterial] {
            guard let mats = node?.geometry?.materials else { return [] }
            for mat in mats {
                mat.emission.intensity = emissionIntensity
            }
            return mats
        }

        private func buildFallbackControllerBody() {
            let mat = SCNMaterial()
            mat.lightingModel = .physicallyBased
            mat.diffuse.contents = NSColor(srgbRed: 0.90, green: 0.92, blue: 0.95, alpha: 1.0)
            mat.roughness.contents = NSNumber(value: 0.30)
            mat.metalness.contents = NSNumber(value: 0.10)

            let box = SCNBox(width: 4.4, height: 2.6, length: 0.9, chamferRadius: 0.35)
            box.materials = [mat]
            let fallbackNode = SCNNode(geometry: box)
            fallbackNode.name = "dualsense-fallback-chassis"
            modelMountNode.addChildNode(fallbackNode)
        }

        // MARK: - Integrated 3D Glass Marble Chamber

        private func buildMarbleChamber() {
            // Centered over controller face at z = +1.12 (+0.041 above stick dome max Z = +1.079)
            marbleChamberNode.position = SCNVector3(0, 0.26, 1.12)
            modelMountNode.addChildNode(marbleChamberNode)

            let boxW = chamberHalfW * 2 + 0.04
            let boxH = chamberHalfH * 2 + 0.04
            let boxDepth: CGFloat = 0.24
            let chamberCenterZ = boxDepth * 0.5

            // Translucent glass enclosure matching Rust CHAMBER_HALF_W=1.0, CHAMBER_HALF_H=0.72
            let glassGeo = SCNBox(width: boxW, height: boxH, length: boxDepth, chamferRadius: 0.08)
            let glassMat = SCNMaterial()
            glassMat.lightingModel = .physicallyBased
            glassMat.diffuse.contents = NSColor(srgbRed: 0.55, green: 0.85, blue: 1.0, alpha: 0.20)
            glassMat.roughness.contents = NSNumber(value: 0.06)
            glassMat.metalness.contents = NSNumber(value: 0.12)
            glassMat.clearCoat.contents = NSNumber(value: 1.0)
            glassMat.clearCoatRoughness.contents = NSNumber(value: 0.04)
            glassMat.isDoubleSided = true
            glassMat.writesToDepthBuffer = false
            glassGeo.materials = [glassMat]
            let glassNode = SCNNode(geometry: glassGeo)
            glassNode.position = SCNVector3(0, 0, chamberCenterZ)
            marbleChamberNode.addChildNode(glassNode)

            // Subtle glowing cyan wireframe rim (front & back rail frames)
            let rimMat = SCNMaterial()
            rimMat.lightingModel = .physicallyBased
            rimMat.diffuse.contents = NSColor(srgbRed: 0.25, green: 0.82, blue: 1.0, alpha: 0.8)
            rimMat.emission.contents = NSColor(srgbRed: 0.10, green: 0.65, blue: 1.15, alpha: 0.85)
            rimMat.emission.intensity = 1.1

            for zOffset in [CGFloat(0.01), boxDepth - 0.01] {
                for yOffset in [-boxH * 0.46, boxH * 0.46] {
                    let rail = SCNBox(width: boxW - 0.12, height: 0.012, length: 0.012, chamferRadius: 0.004)
                    rail.materials = [rimMat]
                    let railNode = SCNNode(geometry: rail)
                    railNode.position = SCNVector3(0, yOffset, zOffset)
                    marbleChamberNode.addChildNode(railNode)
                }
                for xOffset in [-boxW * 0.48, boxW * 0.48] {
                    let sideRail = SCNBox(width: 0.012, height: boxH - 0.12, length: 0.012, chamferRadius: 0.004)
                    sideRail.materials = [rimMat]
                    let sideRailNode = SCNNode(geometry: sideRail)
                    sideRailNode.position = SCNVector3(xOffset, 0, zOffset)
                    marbleChamberNode.addChildNode(sideRailNode)
                }
            }

            // 4 sleek translucent mounting struts anchoring chamber cleanly onto controller shell (z = 1.12 -> 0.78)
            let strutMat = SCNMaterial()
            strutMat.lightingModel = .physicallyBased
            strutMat.diffuse.contents = NSColor(srgbRed: 0.35, green: 0.72, blue: 0.95, alpha: 0.35)
            strutMat.emission.contents = NSColor(srgbRed: 0.08, green: 0.42, blue: 0.85, alpha: 0.35)
            for sx in [-1.0, 1.0] {
                for sy in [-1.0, 1.0] {
                    let strut = SCNCylinder(radius: 0.014, height: 0.34)
                    strut.materials = [strutMat]
                    let strutNode = SCNNode(geometry: strut)
                    strutNode.eulerAngles.x = .pi / 2
                    strutNode.position = SCNVector3(CGFloat(sx) * (boxW * 0.42), CGFloat(sy) * (boxH * 0.38), -0.17)
                    marbleChamberNode.addChildNode(strutNode)
                }
            }

            // Internal Left & Right Impact Flash Walls
            for (isLeft, wallMat) in [(true, leftWallMat), (false, rightWallMat)] {
                let sign: CGFloat = isLeft ? -1 : 1
                wallMat.lightingModel = .physicallyBased
                wallMat.diffuse.contents = NSColor(srgbRed: 0.25, green: 0.85, blue: 1.0, alpha: 0.18)
                wallMat.emission.contents = NSColor.black
                wallMat.emission.intensity = 1.8
                wallMat.writesToDepthBuffer = false

                let wallGeo = SCNBox(width: 0.032, height: boxH * 0.86, length: boxDepth * 0.82, chamferRadius: 0.01)
                wallGeo.materials = [wallMat]
                let wallNode = SCNNode(geometry: wallGeo)
                wallNode.position = SCNVector3(sign * (boxW * 0.475), 0, chamberCenterZ)
                marbleChamberNode.addChildNode(wallNode)
            }

            // Pre-allocate DS_MAX_MARBLES (24) PBR sphere nodes (zero per-frame allocations)
            marbleNodes.removeAll()
            marbleMaterials.removeAll()
            let maxCount = Int(DS_MAX_MARBLES)
            for _ in 0..<maxCount {
                let mat = SCNMaterial()
                mat.lightingModel = .physicallyBased
                let sphere = SCNSphere(radius: 0.09)
                sphere.segmentCount = 28
                sphere.materials = [mat]
                let node = SCNNode(geometry: sphere)
                node.isHidden = true
                marbleChamberNode.addChildNode(node)
                marbleNodes.append(node)
                marbleMaterials.append(mat)
            }
            applyMarbleMaterialPreset(UInt8(DS_MAT_STEEL))
        }

        private func applyMarbleMaterialPreset(_ materialId: UInt8) {
            guard materialId != currentMarbleMaterialId else { return }
            currentMarbleMaterialId = materialId

            for mat in marbleMaterials {
                switch Int32(materialId) {
                case DS_MAT_GLASS:
                    mat.diffuse.contents = NSColor(srgbRed: 0.22, green: 0.82, blue: 1.0, alpha: 0.72)
                    mat.roughness.contents = NSNumber(value: 0.05)
                    mat.metalness.contents = NSNumber(value: 0.08)
                    mat.clearCoat.contents = NSNumber(value: 1.0)
                    mat.clearCoatRoughness.contents = NSNumber(value: 0.03)
                    mat.transparency = 0.82
                case DS_MAT_TUNGSTEN:
                    mat.diffuse.contents = NSColor(srgbRed: 0.24, green: 0.25, blue: 0.29, alpha: 1.0)
                    mat.roughness.contents = NSNumber(value: 0.16)
                    mat.metalness.contents = NSNumber(value: 0.94)
                    mat.clearCoat.contents = NSNumber(value: 0.25)
                    mat.transparency = 1.0
                case DS_MAT_WOOD:
                    mat.diffuse.contents = woodMarbleTexture ?? NSColor(srgbRed: 0.76, green: 0.50, blue: 0.26, alpha: 1.0)
                    mat.roughness.contents = NSNumber(value: 0.42)
                    mat.metalness.contents = NSNumber(value: 0.02)
                    mat.clearCoat.contents = NSNumber(value: 0.35)
                    mat.clearCoatRoughness.contents = NSNumber(value: 0.28)
                    mat.transparency = 1.0
                default: // DS_MAT_STEEL
                    mat.diffuse.contents = NSColor(srgbRed: 0.88, green: 0.91, blue: 0.96, alpha: 1.0)
                    mat.roughness.contents = NSNumber(value: 0.08)
                    mat.metalness.contents = NSNumber(value: 0.98)
                    mat.clearCoat.contents = NSNumber(value: 0.45)
                    mat.transparency = 1.0
                }
            }
        }

        // MARK: - 120 FPS SceneKit Frame Loop

        public func renderer(_ renderer: any SCNSceneRenderer, updateAtTime time: TimeInterval) {
            var inputSnap = DsInputState()
            var imuSnap = DsImuOutput()
            var marbleSnap = DsMarbleSnapshot()
            var lightbarRGB: (UInt8, UInt8, UInt8) = (0, 140, 255)
            var playerLeds: UInt8 = 0
            var muteLedMode: UInt8 = 0
            var showMarbles = true
            var followImu = true
            var l2Glow: Float = 0
            var r2Glow: Float = 0
            var dirtyVersion: UInt64 = 0
            var needTouchRedraw = false
            var trailsCopy: [[CGPoint]] = []
            var stroke0Copy: [CGPoint] = []
            var stroke1Copy: [CGPoint] = []

            visualState.withLock { vs in
                inputSnap = vs.input
                imuSnap = vs.imu
                marbleSnap = vs.marbles
                lightbarRGB = vs.lightbarRGB
                playerLeds = vs.playerLeds
                muteLedMode = vs.muteLedMode
                showMarbles = vs.showMarbleChamber
                followImu = vs.followImuOrientation
                l2Glow = vs.l2TensionGlow
                r2Glow = vs.r2TensionGlow
                dirtyVersion = vs.touchDirtyVersion

                let activeTouch = vs.input.touch.0.active || vs.input.touch.1.active
                if dirtyVersion != lastTouchDirtyVersion || (activeTouch && (time - lastTouchPulseUpdate) > (1.0 / 60.0)) {
                    needTouchRedraw = true
                    trailsCopy = vs.touchTrails
                    stroke0Copy = vs.activeStroke0
                    stroke1Copy = vs.activeStroke1
                }
            }

            SCNTransaction.begin()
            SCNTransaction.animationDuration = 0

            // 1. Live 6-DOF IMU Orientation (or sleek Hero Angle)
            let targetQuat: simd_quatf
            if followImu {
                let qw = imuSnap.quat.0
                let qx = imuSnap.quat.1
                let qy = imuSnap.quat.2
                let qz = imuSnap.quat.3
                let rawVec = SIMD4<Float>(qx, qy, qz, qw)
                let lenSq = simd_length_squared(rawVec)
                if lenSq > 1e-6 && lenSq.isFinite {
                    targetQuat = simd_quatf(vector: rawVec / sqrt(lenSq))
                } else {
                    targetQuat = simd_quatf(ix: 0, iy: 0, iz: 0, r: 1)
                }
            } else {
                targetQuat = heroRestQuat
            }

            var alignedTarget = targetQuat
            if simd_dot(currentQuat.vector, alignedTarget.vector) < 0 {
                alignedTarget = simd_quatf(vector: -alignedTarget.vector)
            }
            currentQuat = simd_slerp(currentQuat, alignedTarget, 0.65)
            controllerRig.simdOrientation = currentQuat

            // 2. Touchpad Click Depression & Live 512x288 Ink Overlay
            let touchpadPressed = (inputSnap.buttons & UInt32(DS_BTN_TOUCHPAD)) != 0
            touchpadGroupNode.position.z = touchpadPressed ? -0.040 : 0.0

            if needTouchRedraw {
                lastTouchDirtyVersion = dirtyVersion
                lastTouchPulseUpdate = time
                renderTouchpadTextures(
                    trails: trailsCopy,
                    stroke0: stroke0Copy,
                    stroke1: stroke1Copy,
                    t0: inputSnap.touch.0,
                    t1: inputSnap.touch.1,
                    time: time
                )
            }

            // 3. Emissive RGB Lightbar + Dynamic Bounce SCNLight
            if lightbarRGB.0 != lastLightbarRGB.0 || lightbarRGB.1 != lastLightbarRGB.1 || lightbarRGB.2 != lastLightbarRGB.2 {
                lastLightbarRGB = lightbarRGB
                let r = CGFloat(lightbarRGB.0) / 255.0
                let g = CGFloat(lightbarRGB.1) / 255.0
                let b = CGFloat(lightbarRGB.2) / 255.0
                let hdrGlow = NSColor(srgbRed: r * 1.45, green: g * 1.45, blue: b * 1.45, alpha: 1.0)
                let diffuseCol = NSColor(srgbRed: max(0.08, r), green: max(0.08, g), blue: max(0.08, b), alpha: 1.0)
                for mat in lightbarMats {
                    mat.diffuse.contents = diffuseCol
                    mat.emission.contents = hdrGlow
                }
                lightbarBounceLight.color = NSColor(srgbRed: r, green: g, blue: b, alpha: 1.0)
                let maxChan = max(r, max(g, b))
                lightbarBounceLight.intensity = 40 + 210 * maxChan
            }

            // 4. 5 Player Indicator Micro-LEDs
            if playerLeds != lastPlayerLeds {
                lastPlayerLeds = playerLeds
                for i in 0..<playerLedMats.count {
                    let lit = (playerLeds & (1 << UInt8(i))) != 0
                    playerLedMats[i].emission.contents = lit ? ledWhiteColor : ledOffColor
                }
            }

            // 5. Mic Mute Button & Orange LED (0=off, 1=solid, 2=breathing pulse)
            let mutePressed = (inputSnap.buttons & UInt32(DS_BTN_MIC_MUTE)) != 0
            muteGroupNode.position.z = mutePressed ? -0.032 : 0.0
            let muteGlowLevel: CGFloat
            switch muteLedMode {
            case 1:
                muteGlowLevel = 1.0
            case 2:
                muteGlowLevel = 0.22 + 0.78 * CGFloat(0.5 + 0.5 * sin(time * 3.6))
            default:
                muteGlowLevel = mutePressed ? 0.45 : 0.0
            }
            let muteColor: NSColor
            if muteGlowLevel > 0.01 {
                muteColor = NSColor(
                    srgbRed: 1.55 * muteGlowLevel,
                    green: 0.58 * muteGlowLevel,
                    blue: 0.04 * muteGlowLevel,
                    alpha: 1.0
                )
            } else {
                muteColor = ledOffColor
            }
            for mat in muteButtonMats {
                mat.emission.contents = muteColor
            }

            // 6. PS, Create, Options Buttons
            let psPressed = (inputSnap.buttons & UInt32(DS_BTN_PS)) != 0
            psGroupNode.position.z = psPressed ? -0.036 : 0.0
            for mat in psLogoMats {
                mat.emission.contents = psPressed ? psGlowColor : ledOffColor
            }

            let createPressed = (inputSnap.buttons & UInt32(DS_BTN_CREATE)) != 0
            createGroupNode.position.z = createPressed ? -0.036 : 0.0
            for mat in createButtonMats {
                mat.emission.contents = createPressed ? cyanActiveGlow : ledOffColor
            }

            let optionsPressed = (inputSnap.buttons & UInt32(DS_BTN_OPTIONS)) != 0
            optionsGroupNode.position.z = optionsPressed ? -0.036 : 0.0
            for mat in optionsButtonMats {
                mat.emission.contents = optionsPressed ? cyanActiveGlow : ledOffColor
            }

            // 7. 4 Face Buttons (Physical Travel -0.055 along -Z + Neon Glow)
            for fb in faceButtons {
                let pressed = (inputSnap.buttons & fb.bit) != 0
                fb.groupNode.position.z = pressed ? -0.055 : 0.0
                let emitColor = pressed ? fb.glowColor : ledOffColor
                for mat in fb.capMats {
                    mat.emission.contents = emitColor
                }
                for mat in fb.decalMats {
                    mat.emission.contents = emitColor
                }
            }

            // 8. 8-Way D-Pad (hub tilt + arm depression + adjacent arm glow on diagonals)
            let dpad = inputSnap.dpad
            let upOn = (dpad == 0 || dpad == 1 || dpad == 7)
            let rightOn = (dpad == 1 || dpad == 2 || dpad == 3)
            let downOn = (dpad == 3 || dpad == 4 || dpad == 5)
            let leftOn = (dpad == 5 || dpad == 6 || dpad == 7)
            let dpadFlags = [upOn, rightOn, downOn, leftOn]

            let tiltX: Float = (downOn ? 0.085 : 0) + (upOn ? -0.085 : 0)
            let tiltY: Float = (rightOn ? 0.085 : 0) + (leftOn ? -0.085 : 0)
            dpadHubNode.eulerAngles = SCNVector3(CGFloat(tiltX), CGFloat(tiltY), 0)
            dpadHubNode.position.z = CGFloat(dpadHubCenter.z) - ((upOn || rightOn || downOn || leftOn) ? 0.018 : 0.0)

            for idx in 0..<dpadArms.count {
                let on = dpadFlags[idx]
                let arm = dpadArms[idx]
                arm.armNode.position.z = on ? -0.022 : 0.0
                let emit = on ? cyanActiveGlow : ledOffColor
                for mat in arm.materials {
                    mat.emission.contents = emit
                }
            }

            // 9. Left & Right Analog Sticks (±24 deg 2D tilt + L3/R3 plunge + well-ring glow)
            if let leftStick {
                updateStick(
                    leftStick,
                    rawX: inputSnap.lx,
                    rawY: inputSnap.ly,
                    clicked: (inputSnap.buttons & UInt32(DS_BTN_L3)) != 0
                )
            }
            if let rightStick {
                updateStick(
                    rightStick,
                    rawX: inputSnap.rx,
                    rawY: inputSnap.ry,
                    clicked: (inputSnap.buttons & UInt32(DS_BTN_R3)) != 0
                )
            }

            // 10. L1 / R1 Bumpers
            let l1Pressed = (inputSnap.buttons & UInt32(DS_BTN_L1)) != 0
            l1GroupNode.position = SCNVector3(0, l1Pressed ? -0.042 : 0, l1Pressed ? -0.020 : 0)
            for mat in l1Mats {
                mat.emission.contents = l1Pressed ? cyanActiveGlow : ledOffColor
            }

            let r1Pressed = (inputSnap.buttons & UInt32(DS_BTN_R1)) != 0
            r1GroupNode.position = SCNVector3(0, r1Pressed ? -0.042 : 0, r1Pressed ? -0.020 : 0)
            for mat in r1Mats {
                mat.emission.contents = r1Pressed ? cyanActiveGlow : ledOffColor
            }

            // 11. L2 / R2 Adaptive Triggers (0..32 deg hinge pivot + Free->Amber->Crimson force color)
            updateTrigger(
                pivot: l2PivotNode,
                materials: l2Mats,
                rawValue: inputSnap.l2,
                forceStatus: inputSnap.l2_force_status,
                tensionGlow: l2Glow
            )
            updateTrigger(
                pivot: r2PivotNode,
                materials: r2Mats,
                rawValue: inputSnap.r2,
                forceStatus: inputSnap.r2_force_status,
                tensionGlow: r2Glow
            )

            // 12. Integrated 3D Glass Marble Chamber
            marbleChamberNode.isHidden = !showMarbles
            if showMarbles {
                updateMarbles(snapshot: marbleSnap)
            }

            SCNTransaction.commit()
        }

        private func updateStick(_ rig: StickRig, rawX: UInt8, rawY: UInt8, clicked: Bool) {
            let nx = max(-1.0, min(1.0, (Float(rawX) - 128.0) / 127.5))
            let ny = max(-1.0, min(1.0, (Float(rawY) - 128.0) / 127.5))
            let maxRad: Float = 24.0 * .pi / 180.0

            // In +Z-front space: +X rotation tilts +Z stick tip toward -Y (down); +Y rotation tilts +Z tip toward +X (right)
            rig.pivotNode.eulerAngles = SCNVector3(CGFloat(ny * maxRad), CGFloat(nx * maxRad), 0)
            rig.plungeNode.position.z = clicked ? -0.042 : 0.0

            let mag = min(1.0, hypot(nx, ny))
            let ringColor: NSColor
            if clicked {
                ringColor = ledWhiteColor
            } else if mag > 0.07 {
                let intensity = CGFloat(mag)
                ringColor = NSColor(
                    srgbRed: 0.05 * intensity,
                    green: 1.15 * intensity,
                    blue: 1.65 * intensity,
                    alpha: 1.0
                )
            } else {
                ringColor = ledOffColor
            }
            for mat in rig.ringMats {
                mat.emission.contents = ringColor
            }
        }

        private func updateTrigger(
            pivot: SCNNode,
            materials: [SCNMaterial],
            rawValue: UInt8,
            forceStatus: UInt8,
            tensionGlow: Float
        ) {
            let pull = CGFloat(rawValue) / 255.0
            let maxPullRad: CGFloat = 32.0 * .pi / 180.0
            pivot.eulerAngles.x = -pull * maxPullRad

            let statusFactor: CGFloat
            switch forceStatus {
            case 2: statusFactor = 1.0
            case 1: statusFactor = 0.55
            default: statusFactor = 0.0
            }
            let tension = max(statusFactor, CGFloat(max(0.0, min(1.0, tensionGlow))))
            let activity = max(pull, tension)
            let color = activity > 0.02 ? interpolateTriggerColor(tension: tension) : ledOffColor
            let intensity = activity > 0.02 ? (0.18 + 1.05 * activity) : 0.0

            for mat in materials {
                mat.emission.contents = color
                mat.emission.intensity = intensity
            }
        }

        private func interpolateTriggerColor(tension t: CGFloat) -> NSColor {
            if t < 0.5 {
                return lerpColor(trigFreeColor, trigResistColor, t: t * 2.0)
            } else {
                return lerpColor(trigResistColor, trigHeavyColor, t: (t - 0.5) * 2.0)
            }
        }

        private func updateMarbles(snapshot: DsMarbleSnapshot) {
            applyMarbleMaterialPreset(snapshot.material)

            let activeCount = min(Int(snapshot.count), marbleNodes.count)
            withUnsafeBytes(of: snapshot.bodies) { rawBuf in
                let bodies = rawBuf.bindMemory(to: DsMarbleBody.self)
                for i in 0..<marbleNodes.count {
                    let node = marbleNodes[i]
                    if i >= activeCount {
                        node.isHidden = true
                        continue
                    }
                    let body = bodies[i]
                    node.isHidden = false

                    let r = max(0.04, min(0.16, CGFloat(body.radius) * chamberScale))
                    let scale = r / 0.09
                    node.scale = SCNVector3(scale, scale, scale)

                    // +Z-front space: x in -1..1 -> Left..Right (+X), y in -0.72..0.72 -> Grips..Triggers (+Y), lz on chamber tray floor
                    let lx = CGFloat(body.x) * chamberScale
                    let ly = CGFloat(body.y) * chamberScale
                    let lz = 0.015 + r
                    node.position = SCNVector3(lx, ly, lz)

                    let spin = CGFloat(body.spin)
                    node.eulerAngles = SCNVector3(spin * 0.7, -spin, spin * 0.35)

                    let flash = CGFloat(max(0.0, min(1.0, body.flash)))
                    let mat = marbleMaterials[i]
                    if flash > 0.02 {
                        mat.emission.contents = lerpColor(sparkCyanColor, sparkGoldColor, t: flash)
                        mat.emission.intensity = flash * 1.85
                    } else {
                        mat.emission.contents = ledOffColor
                    }
                }
            }

            let impL = CGFloat(max(0.0, min(1.0, snapshot.impact_energy_l)))
            let impR = CGFloat(max(0.0, min(1.0, snapshot.impact_energy_r)))
            leftWallMat.emission.contents = impL > 0.01
                ? NSColor(srgbRed: 0.15 + 1.45 * impL, green: 0.95 * impL, blue: 1.65 * impL, alpha: 1.0)
                : ledOffColor
            rightWallMat.emission.contents = impR > 0.01
                ? NSColor(srgbRed: 1.65 * impR, green: 0.85 * impR, blue: 0.15 + 0.9 * impR, alpha: 1.0)
                : ledOffColor
        }

        // MARK: - Live 512x288 CGContext Touchpad Ink Overlay Renderer

        private func renderTouchpadTextures(
            trails: [[CGPoint]],
            stroke0: [CGPoint],
            stroke1: [CGPoint],
            t0: DsTouchPoint,
            t1: DsTouchPoint,
            time: TimeInterval
        ) {
            guard let diffCtx = touchDiffuseCtx, let emitCtx = touchEmissionCtx else { return }
            let w = CGFloat(touchTexW)
            let h = CGFloat(touchTexH)

            let padMaskPath = makeTouchpadMaskCGPath(width: w, height: h)

            // --- 1. Transparent Ink + Subtle Tech Grid Diffuse Overlay ---
            diffCtx.saveGState()
            diffCtx.clear(CGRect(x: 0, y: 0, width: w, height: h))
            diffCtx.translateBy(x: 0, y: h)
            diffCtx.scaleBy(x: 1, y: -1)

            diffCtx.addPath(padMaskPath)
            diffCtx.clip()

            diffCtx.setStrokeColor(CGColor(srgbRed: 0.35, green: 0.65, blue: 0.92, alpha: 0.18))
            diffCtx.setLineWidth(1.0)
            let cols = 16
            let rows = 9
            for c in 1..<cols {
                let x = w * CGFloat(c) / CGFloat(cols)
                diffCtx.move(to: CGPoint(x: x, y: 0))
                diffCtx.addLine(to: CGPoint(x: x, y: h))
            }
            for r in 1..<rows {
                let y = h * CGFloat(r) / CGFloat(rows)
                diffCtx.move(to: CGPoint(x: 0, y: y))
                diffCtx.addLine(to: CGPoint(x: w, y: y))
            }
            diffCtx.strokePath()

            drawInkStrokes(in: diffCtx, trails: trails, stroke0: stroke0, stroke1: stroke1, w: w, h: h, isEmission: false)
            drawTouchHalos(in: diffCtx, t0: t0, t1: t1, w: w, h: h, time: time, isEmission: false)
            diffCtx.restoreGState()

            // --- 2. Pure Neon Emission Texture ---
            emitCtx.saveGState()
            emitCtx.clear(CGRect(x: 0, y: 0, width: w, height: h))
            emitCtx.translateBy(x: 0, y: h)
            emitCtx.scaleBy(x: 1, y: -1)

            emitCtx.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1))
            emitCtx.fill(CGRect(x: 0, y: 0, width: w, height: h))

            emitCtx.addPath(padMaskPath)
            emitCtx.clip()

            drawInkStrokes(in: emitCtx, trails: trails, stroke0: stroke0, stroke1: stroke1, w: w, h: h, isEmission: true)
            drawTouchHalos(in: emitCtx, t0: t0, t1: t1, w: w, h: h, time: time, isEmission: true)
            emitCtx.restoreGState()

            if let diffImg = diffCtx.makeImage() {
                touchpadScreenMat.diffuse.contents = diffImg
            }
            if let emitImg = emitCtx.makeImage() {
                touchpadScreenMat.emission.contents = emitImg
            }
        }

        private func drawInkStrokes(
            in ctx: CGContext,
            trails: [[CGPoint]],
            stroke0: [CGPoint],
            stroke1: [CGPoint],
            w: CGFloat,
            h: CGFloat,
            isEmission: Bool
        ) {
            ctx.setLineCap(.round)
            ctx.setLineJoin(.round)

            let cyanGlow = CGColor(srgbRed: 0.0, green: 0.90, blue: 1.0, alpha: isEmission ? 0.50 : 0.40)
            let cyanCore = CGColor(srgbRed: 0.10, green: 0.96, blue: 1.0, alpha: 0.98)
            let magentaGlow = CGColor(srgbRed: 1.0, green: 0.16, blue: 0.85, alpha: isEmission ? 0.52 : 0.42)
            let magentaCore = CGColor(srgbRed: 1.0, green: 0.25, blue: 0.90, alpha: 0.98)

            for stroke in trails {
                strokePolyline(in: ctx, points: stroke, w: w, h: h, width: 13.0, color: cyanGlow)
                strokePolyline(in: ctx, points: stroke, w: w, h: h, width: 4.5, color: cyanCore)
            }
            strokePolyline(in: ctx, points: stroke0, w: w, h: h, width: 15.0, color: cyanGlow)
            strokePolyline(in: ctx, points: stroke0, w: w, h: h, width: 5.0, color: cyanCore)

            strokePolyline(in: ctx, points: stroke1, w: w, h: h, width: 15.0, color: magentaGlow)
            strokePolyline(in: ctx, points: stroke1, w: w, h: h, width: 5.0, color: magentaCore)
        }

        private func strokePolyline(
            in ctx: CGContext,
            points: [CGPoint],
            w: CGFloat,
            h: CGFloat,
            width: CGFloat,
            color: CGColor
        ) {
            guard points.count >= 2 else { return }
            ctx.setStrokeColor(color)
            ctx.setLineWidth(width)
            let p0 = CGPoint(x: (points[0].x / 1920.0) * w, y: (points[0].y / 1080.0) * h)
            ctx.beginPath()
            ctx.move(to: p0)
            for i in 1..<points.count {
                let pt = CGPoint(x: (points[i].x / 1920.0) * w, y: (points[i].y / 1080.0) * h)
                ctx.addLine(to: pt)
            }
            ctx.strokePath()
        }

        private func drawTouchHalos(
            in ctx: CGContext,
            t0: DsTouchPoint,
            t1: DsTouchPoint,
            w: CGFloat,
            h: CGFloat,
            time: TimeInterval,
            isEmission: Bool
        ) {
            let pulse = CGFloat(0.85 + 0.15 * sin(time * 9.0))
            if t0.active {
                let pt = CGPoint(x: (CGFloat(t0.x) / 1920.0) * w, y: (CGFloat(t0.y) / 1080.0) * h)
                drawSingleHalo(in: ctx, center: pt, pulse: pulse, r: 0.0, g: 0.94, b: 1.0, isEmission: isEmission)
            }
            if t1.active {
                let pt = CGPoint(x: (CGFloat(t1.x) / 1920.0) * w, y: (CGFloat(t1.y) / 1080.0) * h)
                drawSingleHalo(in: ctx, center: pt, pulse: pulse, r: 1.0, g: 0.18, b: 0.88, isEmission: isEmission)
            }
        }

        private func drawSingleHalo(
            in ctx: CGContext,
            center: CGPoint,
            pulse: CGFloat,
            r: CGFloat,
            g: CGFloat,
            b: CGFloat,
            isEmission: Bool
        ) {
            let outerR: CGFloat = 24.0 * pulse
            ctx.setFillColor(CGColor(srgbRed: r, green: g, blue: b, alpha: isEmission ? 0.38 : 0.30))
            ctx.fillEllipse(in: CGRect(x: center.x - outerR, y: center.y - outerR, width: outerR * 2, height: outerR * 2))

            let ringR: CGFloat = 15.0 * pulse
            ctx.setStrokeColor(CGColor(srgbRed: r, green: g, blue: b, alpha: 0.98))
            ctx.setLineWidth(2.4)
            ctx.strokeEllipse(in: CGRect(x: center.x - ringR, y: center.y - ringR, width: ringR * 2, height: ringR * 2))

            let coreR: CGFloat = 5.5
            ctx.setFillColor(CGColor(srgbRed: 1.0, green: 1.0, blue: 1.0, alpha: 0.98))
            ctx.fillEllipse(in: CGRect(x: center.x - coreR, y: center.y - coreR, width: coreR * 2, height: coreR * 2))
        }

        private func makeTouchpadMaskCGPath(width w: CGFloat, height h: CGFloat) -> CGPath {
            let p = CGMutablePath()
            let insetTop: CGFloat = 6
            let insetBot: CGFloat = w * 0.048
            let cr: CGFloat = 16
            p.move(to: CGPoint(x: insetTop + cr, y: 4))
            p.addLine(to: CGPoint(x: w - insetTop - cr, y: 4))
            p.addQuadCurve(to: CGPoint(x: w - insetTop, y: 4 + cr), control: CGPoint(x: w - insetTop, y: 4))
            p.addLine(to: CGPoint(x: w - insetBot, y: h - 4 - cr))
            p.addQuadCurve(to: CGPoint(x: w - insetBot - cr, y: h - 4), control: CGPoint(x: w - insetBot, y: h - 4))
            p.addLine(to: CGPoint(x: insetBot + cr, y: h - 4))
            p.addQuadCurve(to: CGPoint(x: insetBot, y: h - 4 - cr), control: CGPoint(x: insetBot, y: h - 4))
            p.addLine(to: CGPoint(x: insetTop, y: 4 + cr))
            p.addQuadCurve(to: CGPoint(x: insetTop + cr, y: 4), control: CGPoint(x: insetTop, y: 4))
            p.closeSubpath()
            return p
        }

        // MARK: - Studio Environment & Procedural Textures

        private func makeBackdropGradientImage(width: Int, height: Int) -> NSImage {
            let size = NSSize(width: width, height: height)
            return NSImage(size: size, flipped: false) { rect in
                let colors = [
                    NSColor(srgbRed: 0.075, green: 0.115, blue: 0.215, alpha: 1.0),
                    NSColor(srgbRed: 0.032, green: 0.045, blue: 0.095, alpha: 1.0),
                    NSColor(srgbRed: 0.012, green: 0.015, blue: 0.032, alpha: 1.0),
                ]
                let grad = NSGradient(colors: colors, atLocations: [0.0, 0.55, 1.0], colorSpace: .sRGB)
                grad?.draw(
                    fromCenter: NSPoint(x: rect.midX, y: rect.midY + rect.height * 0.06),
                    radius: 0,
                    toCenter: NSPoint(x: rect.midX, y: rect.midY),
                    radius: rect.width * 0.72,
                    options: [.drawsAfterEndingLocation]
                )
                return true
            }
        }

        private func makeStudioReflectionMap(width: Int, height: Int) -> NSImage {
            let size = NSSize(width: width, height: height)
            return NSImage(size: size, flipped: false) { rect in
                // Rich soft studio dome so metallic stick shafts & micro-textured dark plastics show crisp specular depth
                let skyColors = [
                    NSColor(srgbRed: 0.22, green: 0.26, blue: 0.36, alpha: 1.0),
                    NSColor(srgbRed: 0.11, green: 0.14, blue: 0.22, alpha: 1.0),
                    NSColor(srgbRed: 0.05, green: 0.07, blue: 0.12, alpha: 1.0),
                ]
                NSGradient(colors: skyColors, atLocations: [0.0, 0.5, 1.0], colorSpace: .sRGB)?.draw(in: rect, angle: -90)

                // Overhead warm-white studio softbox
                let topBox = NSRect(x: rect.width * 0.18, y: rect.height * 0.68, width: rect.width * 0.64, height: rect.height * 0.20)
                NSColor(srgbRed: 0.95, green: 0.97, blue: 1.0, alpha: 0.94).setFill()
                NSBezierPath(roundedRect: topBox, xRadius: 24, yRadius: 24).fill()

                // Front soft key reflector panel
                let frontBox = NSRect(x: rect.width * 0.36, y: rect.height * 0.44, width: rect.width * 0.28, height: rect.height * 0.14)
                NSColor(srgbRed: 0.72, green: 0.80, blue: 0.94, alpha: 0.55).setFill()
                NSBezierPath(roundedRect: frontBox, xRadius: 18, yRadius: 18).fill()

                // Left cool cyan rim softbox
                let leftBox = NSRect(x: rect.width * 0.05, y: rect.height * 0.36, width: rect.width * 0.22, height: rect.height * 0.16)
                NSColor(srgbRed: 0.25, green: 0.82, blue: 1.0, alpha: 0.80).setFill()
                NSBezierPath(roundedRect: leftBox, xRadius: 18, yRadius: 18).fill()

                // Right electric indigo rim softbox
                let rightBox = NSRect(x: rect.width * 0.73, y: rect.height * 0.36, width: rect.width * 0.22, height: rect.height * 0.16)
                NSColor(srgbRed: 0.48, green: 0.52, blue: 1.0, alpha: 0.75).setFill()
                NSBezierPath(roundedRect: rightBox, xRadius: 18, yRadius: 18).fill()

                // Soft horizon bounce strip
                let horizon = NSRect(x: 0, y: rect.height * 0.14, width: rect.width, height: rect.height * 0.05)
                NSColor(srgbRed: 0.24, green: 0.34, blue: 0.54, alpha: 0.50).setFill()
                horizon.fill()
                return true
            }
        }

        private func makeWoodGrainImage(size: Int) -> NSImage {
            let s = CGFloat(size)
            return NSImage(size: NSSize(width: s, height: s), flipped: false) { rect in
                NSColor(srgbRed: 0.76, green: 0.49, blue: 0.24, alpha: 1.0).setFill()
                rect.fill()

                for i in 0..<26 {
                    let y = s * CGFloat(i) / 26.0
                    let alpha = 0.12 + 0.10 * sin(Double(i) * 0.9)
                    NSColor(srgbRed: 0.46, green: 0.25, blue: 0.10, alpha: alpha).setStroke()
                    let p = NSBezierPath()
                    p.lineWidth = 2.6
                    p.move(to: NSPoint(x: 0, y: y))
                    p.curve(
                        to: NSPoint(x: s, y: y + CGFloat(sin(Double(i))) * 6.0),
                        controlPoint1: NSPoint(x: s * 0.33, y: y + 5.0),
                        controlPoint2: NSPoint(x: s * 0.66, y: y - 5.0)
                    )
                    p.stroke()
                }
                return true
            }
        }

        private func lerpColor(_ a: NSColor, _ b: NSColor, t: CGFloat) -> NSColor {
            let ca = a.usingColorSpace(.sRGB) ?? a
            let cb = b.usingColorSpace(.sRGB) ?? b
            let u = max(0, min(1, t))
            return NSColor(
                srgbRed: ca.redComponent + (cb.redComponent - ca.redComponent) * u,
                green: ca.greenComponent + (cb.greenComponent - ca.greenComponent) * u,
                blue: ca.blueComponent + (cb.blueComponent - ca.blueComponent) * u,
                alpha: ca.alphaComponent + (cb.alphaComponent - ca.alphaComponent) * u
            )
        }
    }
}
