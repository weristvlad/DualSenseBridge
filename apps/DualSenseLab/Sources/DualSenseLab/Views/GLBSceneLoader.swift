import AppKit
import Foundation
import SceneKit
import simd

/// Errors thrown while locating or parsing an uncompressed glTF 2.0 binary (`.glb`) asset.
public enum GLBLoaderError: Error, LocalizedError {
    case fileNotFound
    case invalidHeader
    case missingJSONChunk
    case missingBINChunk
    case invalidJSON(Error)
    case invalidBufferAccess(String)
    case unsupportedFormat(String)

    public var errorDescription: String? {
        switch self {
        case .fileNotFound:
            return "Could not locate dualsense.glb resource."
        case .invalidHeader:
            return "Invalid GLB header (expected glTF v2 binary container)."
        case .missingJSONChunk:
            return "GLB is missing required JSON chunk."
        case .missingBINChunk:
            return "GLB is missing required BIN chunk."
        case .invalidJSON(let err):
            return "Failed to decode glTF JSON: \(err.localizedDescription)"
        case .invalidBufferAccess(let detail):
            return "Invalid glTF buffer/accessor range: \(detail)"
        case .unsupportedFormat(let detail):
            return "Unsupported glTF feature: \(detail)"
        }
    }
}

/// Result of loading a `.glb` scene into SceneKit nodes and PBR materials.
public struct LoadedGLBScene {
    public let rootNode: SCNNode
    public let nodesByName: [String: SCNNode]
    public let touchpadInkOverlayGeometry: SCNGeometry?
}

/// Pure-Swift glTF 2.0 binary (`.glb`) loader targeting SceneKit PBR (`SCNMaterial.lightingModel = .physicallyBased`).
public enum GLBSceneLoader {
    private static let glbMagic: UInt32 = 0x46546C67 // "glTF"
    private static let glbVersion2: UInt32 = 2
    private static let chunkTypeJSON: UInt32 = 0x4E4F534A // "JSON"
    private static let chunkTypeBIN: UInt32 = 0x004E4942 // "BIN\0"

    // MARK: - Public Entry Points

    /// Locates `dualsense.glb` across bundled `.app` Resources and local SwiftPM / repo development paths.
    public static func locateDualSenseGLB() -> URL? {
        let fm = FileManager.default

        // 1. Main bundle resource lookup
        if let url = Bundle.main.url(forResource: "dualsense", withExtension: "glb"),
           fm.fileExists(atPath: url.path) {
            return url
        }

        // 2. Main bundle resourceURL direct path
        if let url = Bundle.main.resourceURL?.appendingPathComponent("dualsense.glb"),
           fm.fileExists(atPath: url.path) {
            return url
        }

        // 3. Development fallback paths relative to cwd / bundle / executable ancestors
        var candidates: [URL] = []
        let cwdURL = URL(fileURLWithPath: fm.currentDirectoryPath, isDirectory: true)
        candidates.append(cwdURL.appendingPathComponent("apps/DualSenseLab/Resources/dualsense.glb"))
        candidates.append(cwdURL.appendingPathComponent("Resources/dualsense.glb"))
        candidates.append(cwdURL.appendingPathComponent("dualsense.glb"))

        var probeRoots: [URL] = [cwdURL, Bundle.main.bundleURL]
        if let exeURL = Bundle.main.executableURL {
            probeRoots.append(exeURL.deletingLastPathComponent())
        }
        if let arg0 = CommandLine.arguments.first, !arg0.isEmpty {
            probeRoots.append(URL(fileURLWithPath: arg0).deletingLastPathComponent())
        }

        for root in probeRoots {
            var dir = root.standardizedFileURL
            for _ in 0..<8 {
                candidates.append(dir.appendingPathComponent("apps/DualSenseLab/Resources/dualsense.glb"))
                candidates.append(dir.appendingPathComponent("Resources/dualsense.glb"))
                let parent = dir.deletingLastPathComponent()
                if parent.path == dir.path { break }
                dir = parent
            }
        }

        for candidate in candidates where fm.fileExists(atPath: candidate.path) {
            return candidate
        }
        return nil
    }

    /// Loads `dualsense.glb` from the default bundle or dev resource paths.
    public static func loadDualSense() throws -> LoadedGLBScene {
        guard let url = locateDualSenseGLB() else {
            throw GLBLoaderError.fileNotFound
        }
        return try loadScene(url: url)
    }

    /// Parses and instantiates a `.glb` file from disk into a SceneKit hierarchy.
    public static func loadScene(url: URL) throws -> LoadedGLBScene {
        let data = try Data(contentsOf: url)
        return try loadScene(data: data)
    }

    /// Parses and instantiates an in-memory `.glb` payload into a SceneKit hierarchy.
    public static func loadScene(data: Data) throws -> LoadedGLBScene {
        guard data.count >= 12 else {
            throw GLBLoaderError.invalidHeader
        }
        let magic = readUInt32LE(data, at: 0)
        let version = readUInt32LE(data, at: 4)
        let declaredLength = readUInt32LE(data, at: 8)
        guard magic == glbMagic, version == glbVersion2, Int(declaredLength) <= data.count else {
            throw GLBLoaderError.invalidHeader
        }

        var jsonChunkData: Data?
        var binChunkData: Data?

        var offset = 12
        while offset + 8 <= data.count {
            let chunkLength = Int(readUInt32LE(data, at: offset))
            let chunkType = readUInt32LE(data, at: offset + 4)
            let payloadStart = offset + 8
            let payloadEnd = payloadStart + chunkLength
            guard payloadEnd <= data.count else {
                throw GLBLoaderError.invalidHeader
            }

            if chunkType == chunkTypeJSON && jsonChunkData == nil {
                jsonChunkData = data.subdata(in: payloadStart..<payloadEnd)
            } else if chunkType == chunkTypeBIN && binChunkData == nil {
                binChunkData = data.subdata(in: payloadStart..<payloadEnd)
            }
            offset = payloadEnd
        }

        guard let jsonData = jsonChunkData else {
            throw GLBLoaderError.missingJSONChunk
        }
        guard let binData = binChunkData else {
            throw GLBLoaderError.missingBINChunk
        }

        let doc: GLTFDocument
        do {
            doc = try JSONDecoder().decode(GLTFDocument.self, from: jsonData)
        } catch {
            throw GLBLoaderError.invalidJSON(error)
        }

        if let requiredExts = doc.extensionsRequired, !requiredExts.isEmpty {
            throw GLBLoaderError.unsupportedFormat("extensionsRequired: \(requiredExts.joined(separator: ", "))")
        }

        let context = GLBBuildContext(doc: doc, binData: binData)
        return try context.buildScene()
    }

    // MARK: - Internal Build Context

    private final class GLBBuildContext {
        let doc: GLTFDocument
        let binData: Data
        var decodedImages: [Int: CGImage] = [:]
        var splitMRCache: [MRCacheKey: (roughness: CGImage?, metalness: CGImage?)] = [:]
        var templateMaterials: [Int: SCNMaterial] = [:]
        var fallbackMaterial: SCNMaterial?
        var nodesByName: [String: SCNNode] = [:]

        struct MRCacheKey: Hashable {
            let imageIndex: Int
            let roughnessFactorBits: UInt32
            let metallicFactorBits: UInt32
        }

        init(doc: GLTFDocument, binData: Data) {
            self.doc = doc
            self.binData = binData
        }

        func buildScene() throws -> LoadedGLBScene {
            let rootNode = SCNNode()
            rootNode.name = "GLBSceneRoot"

            let scenes = doc.scenes ?? []
            let rootIndices: [Int]
            if !scenes.isEmpty {
                let activeIdx = max(0, min(scenes.count - 1, doc.scene ?? 0))
                rootIndices = scenes[activeIdx].nodes ?? []
            } else if let nodes = doc.nodes, !nodes.isEmpty {
                rootIndices = [0]
            } else {
                rootIndices = []
            }

            var visited: Set<Int> = []
            for nodeIdx in rootIndices {
                let child = try buildNode(index: nodeIdx, visited: &visited)
                rootNode.addChildNode(child)
            }

            let overlayGeo = try buildTouchpadInkOverlayGeometry()
            return LoadedGLBScene(
                rootNode: rootNode,
                nodesByName: nodesByName,
                touchpadInkOverlayGeometry: overlayGeo
            )
        }

        private func buildNode(index: Int, visited: inout Set<Int>) throws -> SCNNode {
            let nodes = doc.nodes ?? []
            guard index >= 0, index < nodes.count else {
                throw GLBLoaderError.invalidBufferAccess("node index \(index) out of range")
            }
            guard !visited.contains(index) else {
                throw GLBLoaderError.unsupportedFormat("cyclic node hierarchy at index \(index)")
            }
            visited.insert(index)

            let gNode = nodes[index]
            let scnNode = SCNNode()
            if let name = gNode.name, !name.isEmpty {
                scnNode.name = name
                nodesByName[name] = scnNode
            }

            applyTransform(from: gNode, to: scnNode)

            if let meshIdx = gNode.mesh {
                scnNode.geometry = try buildGeometry(meshIndex: meshIdx)
            }

            if let children = gNode.children {
                for childIdx in children {
                    let childNode = try buildNode(index: childIdx, visited: &visited)
                    scnNode.addChildNode(childNode)
                }
            }

            return scnNode
        }

        private func applyTransform(from gNode: GLTFNode, to scnNode: SCNNode) {
            if let m = gNode.matrix, m.count == 16 {
                let col0 = SIMD4<Float>(m[0], m[1], m[2], m[3])
                let col1 = SIMD4<Float>(m[4], m[5], m[6], m[7])
                let col2 = SIMD4<Float>(m[8], m[9], m[10], m[11])
                let col3 = SIMD4<Float>(m[12], m[13], m[14], m[15])
                scnNode.simdTransform = simd_float4x4(col0, col1, col2, col3)
                return
            }

            if let t = gNode.translation, t.count == 3 {
                scnNode.simdPosition = SIMD3<Float>(t[0], t[1], t[2])
            }
            if let r = gNode.rotation, r.count == 4 {
                scnNode.simdOrientation = simd_quatf(ix: r[0], iy: r[1], iz: r[2], r: r[3])
            }
            if let s = gNode.scale, s.count == 3 {
                scnNode.simdScale = SIMD3<Float>(s[0], s[1], s[2])
            }
        }

        // MARK: - Geometry Building

        private func buildGeometry(meshIndex: Int) throws -> SCNGeometry {
            let meshes = doc.meshes ?? []
            guard meshIndex >= 0, meshIndex < meshes.count else {
                throw GLBLoaderError.invalidBufferAccess("mesh index \(meshIndex) out of range")
            }
            let mesh = meshes[meshIndex]
            guard !mesh.primitives.isEmpty else {
                throw GLBLoaderError.invalidBufferAccess("mesh \(meshIndex) has no primitives")
            }

            // Build per-primitive sources/elements; dualsense.glb has single-primitive meshes,
            // and multi-primitive meshes are also handled cleanly if encountered.
            if mesh.primitives.count == 1 {
                let prim = mesh.primitives[0]
                let (sources, element, baseMat) = try buildPrimitiveData(prim)
                let geometry = SCNGeometry(sources: sources, elements: [element])
                // Clone SCNMaterial per node so per-control emission/opacity edits stay strictly isolated.
                geometry.materials = [cloneMaterial(baseMat)]
                return geometry
            }

            // Multi-primitive fallback: merge vertices/indices sequentially with one element per primitive.
            var mergedPos = Data()
            var mergedNorm = Data()
            var mergedUV = Data()
            var totalVerts = 0
            var elements: [SCNGeometryElement] = []
            var materials: [SCNMaterial] = []
            var hasNorm = true
            var hasUV = true

            for prim in mesh.primitives {
                guard let posIdx = prim.attributes["POSITION"] else {
                    throw GLBLoaderError.invalidBufferAccess("primitive missing POSITION")
                }
                let posBuf = try extractTightAccessorData(accessorIndex: posIdx, expectedType: "VEC3", expectedComponentType: 5126)
                let vCount = posBuf.count
                mergedPos.append(posBuf.data)

                if let normIdx = prim.attributes["NORMAL"], hasNorm {
                    let normBuf = try extractTightAccessorData(accessorIndex: normIdx, expectedType: "VEC3", expectedComponentType: 5126)
                    if normBuf.count == vCount {
                        mergedNorm.append(normBuf.data)
                    } else {
                        hasNorm = false
                    }
                } else {
                    hasNorm = false
                }

                if let uvIdx = prim.attributes["TEXCOORD_0"], hasUV {
                    let uvBuf = try extractTightAccessorData(accessorIndex: uvIdx, expectedType: "VEC2", expectedComponentType: 5126)
                    if uvBuf.count == vCount {
                        mergedUV.append(uvBuf.data)
                    } else {
                        hasUV = false
                    }
                } else {
                    hasUV = false
                }

                let idxList = try readIndexArrayUInt32(primitive: prim, vertexCount: vCount)
                var shiftedData = Data(capacity: idxList.count * 4)
                let baseVertex = UInt32(totalVerts)
                for rawIdx in idxList {
                    var shifted = rawIdx &+ baseVertex
                    withUnsafeBytes(of: &shifted) { shiftedData.append(contentsOf: $0) }
                }
                let element = SCNGeometryElement(
                    data: shiftedData,
                    primitiveType: .triangles,
                    primitiveCount: idxList.count / 3,
                    bytesPerIndex: 4
                )
                elements.append(element)
                materials.append(cloneMaterial(try resolveMaterial(index: prim.material)))
                totalVerts += vCount
            }

            var sources: [SCNGeometrySource] = [
                SCNGeometrySource(
                    data: mergedPos,
                    semantic: .vertex,
                    vectorCount: totalVerts,
                    usesFloatComponents: true,
                    componentsPerVector: 3,
                    bytesPerComponent: 4,
                    dataOffset: 0,
                    dataStride: 12
                )
            ]
            if hasNorm {
                sources.append(
                    SCNGeometrySource(
                        data: mergedNorm,
                        semantic: .normal,
                        vectorCount: totalVerts,
                        usesFloatComponents: true,
                        componentsPerVector: 3,
                        bytesPerComponent: 4,
                        dataOffset: 0,
                        dataStride: 12
                    )
                )
            }
            if hasUV {
                sources.append(
                    SCNGeometrySource(
                        data: mergedUV,
                        semantic: .texcoord,
                        vectorCount: totalVerts,
                        usesFloatComponents: true,
                        componentsPerVector: 2,
                        bytesPerComponent: 4,
                        dataOffset: 0,
                        dataStride: 8
                    )
                )
            }

            let geometry = SCNGeometry(sources: sources, elements: elements)
            geometry.materials = materials
            return geometry
        }

        private func buildPrimitiveData(_ prim: GLTFPrimitive) throws -> ([SCNGeometrySource], SCNGeometryElement, SCNMaterial) {
            let mode = prim.mode ?? 4
            guard mode == 4 else {
                throw GLBLoaderError.unsupportedFormat("primitive mode \(mode) (expected 4 / triangles)")
            }
            guard let posIdx = prim.attributes["POSITION"] else {
                throw GLBLoaderError.invalidBufferAccess("primitive missing POSITION attribute")
            }

            let posSlice = try extractTightAccessorData(accessorIndex: posIdx, expectedType: "VEC3", expectedComponentType: 5126)
            var sources: [SCNGeometrySource] = [
                SCNGeometrySource(
                    data: posSlice.data,
                    semantic: .vertex,
                    vectorCount: posSlice.count,
                    usesFloatComponents: true,
                    componentsPerVector: 3,
                    bytesPerComponent: 4,
                    dataOffset: 0,
                    dataStride: 12
                )
            ]

            if let normIdx = prim.attributes["NORMAL"] {
                let normSlice = try extractTightAccessorData(accessorIndex: normIdx, expectedType: "VEC3", expectedComponentType: 5126)
                sources.append(
                    SCNGeometrySource(
                        data: normSlice.data,
                        semantic: .normal,
                        vectorCount: normSlice.count,
                        usesFloatComponents: true,
                        componentsPerVector: 3,
                        bytesPerComponent: 4,
                        dataOffset: 0,
                        dataStride: 12
                    )
                )
            }

            if let uvIdx = prim.attributes["TEXCOORD_0"] {
                let uvSlice = try extractTightAccessorData(accessorIndex: uvIdx, expectedType: "VEC2", expectedComponentType: 5126)
                sources.append(
                    SCNGeometrySource(
                        data: uvSlice.data,
                        semantic: .texcoord,
                        vectorCount: uvSlice.count,
                        usesFloatComponents: true,
                        componentsPerVector: 2,
                        bytesPerComponent: 4,
                        dataOffset: 0,
                        dataStride: 8
                    )
                )
            }

            let element: SCNGeometryElement
            if let indicesIdx = prim.indices {
                let accessors = doc.accessors ?? []
                guard indicesIdx >= 0, indicesIdx < accessors.count else {
                    throw GLBLoaderError.invalidBufferAccess("index accessor \(indicesIdx) out of range")
                }
                let idxAcc = accessors[indicesIdx]
                let bytesPerIndex: Int
                switch idxAcc.componentType {
                case 5121: bytesPerIndex = 1 // UNSIGNED_BYTE
                case 5123: bytesPerIndex = 2 // UNSIGNED_SHORT
                case 5125: bytesPerIndex = 4 // UNSIGNED_INT
                default:
                    throw GLBLoaderError.unsupportedFormat("index componentType \(idxAcc.componentType)")
                }
                let idxSlice = try extractTightAccessorData(
                    accessorIndex: indicesIdx,
                    expectedType: "SCALAR",
                    expectedComponentType: idxAcc.componentType
                )
                element = SCNGeometryElement(
                    data: idxSlice.data,
                    primitiveType: .triangles,
                    primitiveCount: idxSlice.count / 3,
                    bytesPerIndex: bytesPerIndex
                )
            } else {
                var seq = Data(capacity: posSlice.count * 4)
                for i in 0..<posSlice.count {
                    var v = UInt32(i)
                    withUnsafeBytes(of: &v) { seq.append(contentsOf: $0) }
                }
                element = SCNGeometryElement(
                    data: seq,
                    primitiveType: .triangles,
                    primitiveCount: posSlice.count / 3,
                    bytesPerIndex: 4
                )
            }

            let material = try resolveMaterial(index: prim.material)
            return (sources, element, material)
        }

        // MARK: - Touchpad Ink Overlay Geometry

        /// Extracts front-facing curved triangles (`normal.z > 0.55 && pos.z > 0.72`) from
        /// `touchpad__surface__Object_10_2`, offsets vertices `+0.005` along unit normal, and assigns
        /// normalized planar UVs (`u = (x + 1.054) / 2.108`, `v = (1.533 - y) / 0.987`).
        private func buildTouchpadInkOverlayGeometry() throws -> SCNGeometry? {
            let nodes = doc.nodes ?? []
            guard let tpNode = nodes.first(where: { $0.name == "touchpad__surface__Object_10_2" }),
                  let meshIdx = tpNode.mesh else {
                return nil
            }
            let meshes = doc.meshes ?? []
            guard meshIdx >= 0, meshIdx < meshes.count,
                  let prim = meshes[meshIdx].primitives.first,
                  let posIdx = prim.attributes["POSITION"],
                  let normIdx = prim.attributes["NORMAL"] else {
                return nil
            }

            let posSlice = try extractTightAccessorData(accessorIndex: posIdx, expectedType: "VEC3", expectedComponentType: 5126)
            let normSlice = try extractTightAccessorData(accessorIndex: normIdx, expectedType: "VEC3", expectedComponentType: 5126)
            guard posSlice.count == normSlice.count else { return nil }

            let indices = try readIndexArrayUInt32(primitive: prim, vertexCount: posSlice.count)
            guard indices.count >= 3 else { return nil }

            var positions: [SIMD3<Float>] = []
            var normals: [SIMD3<Float>] = []
            positions.reserveCapacity(posSlice.count)
            normals.reserveCapacity(normSlice.count)

            posSlice.data.withUnsafeBytes { pRaw in
                normSlice.data.withUnsafeBytes { nRaw in
                    for i in 0..<posSlice.count {
                        let pOff = i * 12
                        let px = readFloat32LE(pRaw, at: pOff)
                        let py = readFloat32LE(pRaw, at: pOff + 4)
                        let pz = readFloat32LE(pRaw, at: pOff + 8)
                        positions.append(SIMD3<Float>(px, py, pz))

                        let nx = readFloat32LE(nRaw, at: pOff)
                        let ny = readFloat32LE(nRaw, at: pOff + 4)
                        let nz = readFloat32LE(nRaw, at: pOff + 8)
                        normals.append(SIMD3<Float>(nx, ny, nz))
                    }
                }
            }

            var remap: [Int: UInt16] = [:]
            var outPos: [Float] = []
            var outNorm: [Float] = []
            var outUV: [Float] = []
            var outIndices: [UInt16] = []

            let normalOffset: Float = 0.005

            for t in stride(from: 0, to: indices.count - 2, by: 3) {
                let i0 = Int(indices[t])
                let i1 = Int(indices[t + 1])
                let i2 = Int(indices[t + 2])
                guard i0 < positions.count, i1 < positions.count, i2 < positions.count else { continue }

                let keep = (normals[i0].z > 0.55 && positions[i0].z > 0.72) &&
                    (normals[i1].z > 0.55 && positions[i1].z > 0.72) &&
                    (normals[i2].z > 0.55 && positions[i2].z > 0.72)
                guard keep else { continue }

                for origIdx in [i0, i1, i2] {
                    if let mapped = remap[origIdx] {
                        outIndices.append(mapped)
                    } else {
                        let nextIdx = outPos.count / 3
                        guard nextIdx <= Int(UInt16.max) else { continue }
                        let p = positions[origIdx]
                        let nRawVec = normals[origIdx]
                        let nLen = simd_length(nRawVec)
                        let n = nLen > 1e-6 ? (nRawVec / nLen) : SIMD3<Float>(0, 0, 1)
                        let lifted = p + n * normalOffset

                        let u = max(Float(0.0), min(Float(1.0), (p.x + 1.054) / 2.108))
                        let v = max(Float(0.0), min(Float(1.0), (1.533 - p.y) / 0.987))

                        outPos.append(lifted.x)
                        outPos.append(lifted.y)
                        outPos.append(lifted.z)
                        outNorm.append(n.x)
                        outNorm.append(n.y)
                        outNorm.append(n.z)
                        outUV.append(u)
                        outUV.append(v)

                        let newIdx = UInt16(nextIdx)
                        remap[origIdx] = newIdx
                        outIndices.append(newIdx)
                    }
                }
            }

            guard !outIndices.isEmpty else { return nil }
            let vertCount = outPos.count / 3

            let posData = outPos.withUnsafeBytes { Data($0) }
            let normData = outNorm.withUnsafeBytes { Data($0) }
            let uvData = outUV.withUnsafeBytes { Data($0) }
            let idxData = outIndices.withUnsafeBytes { Data($0) }

            let sources = [
                SCNGeometrySource(
                    data: posData,
                    semantic: .vertex,
                    vectorCount: vertCount,
                    usesFloatComponents: true,
                    componentsPerVector: 3,
                    bytesPerComponent: 4,
                    dataOffset: 0,
                    dataStride: 12
                ),
                SCNGeometrySource(
                    data: normData,
                    semantic: .normal,
                    vectorCount: vertCount,
                    usesFloatComponents: true,
                    componentsPerVector: 3,
                    bytesPerComponent: 4,
                    dataOffset: 0,
                    dataStride: 12
                ),
                SCNGeometrySource(
                    data: uvData,
                    semantic: .texcoord,
                    vectorCount: vertCount,
                    usesFloatComponents: true,
                    componentsPerVector: 2,
                    bytesPerComponent: 4,
                    dataOffset: 0,
                    dataStride: 8
                ),
            ]
            let element = SCNGeometryElement(
                data: idxData,
                primitiveType: .triangles,
                primitiveCount: outIndices.count / 3,
                bytesPerIndex: 2
            )
            return SCNGeometry(sources: sources, elements: [element])
        }

        // MARK: - Materials & Textures

        private func resolveMaterial(index: Int?) throws -> SCNMaterial {
            guard let matIdx = index else {
                if let existing = fallbackMaterial { return existing }
                let m = SCNMaterial()
                m.lightingModel = .physicallyBased
                m.diffuse.contents = NSColor(srgbRed: 0.8, green: 0.8, blue: 0.8, alpha: 1.0)
                m.roughness.contents = NSNumber(value: 0.5)
                m.metalness.contents = NSNumber(value: 0.0)
                fallbackMaterial = m
                return m
            }

            if let cached = templateMaterials[matIdx] {
                return cached
            }

            let materials = doc.materials ?? []
            guard matIdx >= 0, matIdx < materials.count else {
                throw GLBLoaderError.invalidBufferAccess("material index \(matIdx) out of range")
            }

            let gMat = materials[matIdx]
            let scnMat = SCNMaterial()
            scnMat.name = gMat.name
            scnMat.lightingModel = .physicallyBased
            scnMat.isDoubleSided = gMat.doubleSided ?? false

            let pbr = gMat.pbrMetallicRoughness
            let baseFactor = pbr?.baseColorFactor ?? [1.0, 1.0, 1.0, 1.0]
            let alphaFactor = baseFactor.count >= 4 ? CGFloat(max(0.0, min(1.0, baseFactor[3]))) : 1.0

            if let baseTexInfo = pbr?.baseColorTexture,
               let decoded = try decodeTexture(index: baseTexInfo.index) {
                scnMat.diffuse.contents = decoded.image
                applySampler(decoded.sampler, to: scnMat.diffuse)
                if alphaFactor < 0.999 {
                    scnMat.transparency = alphaFactor
                }
            } else {
                let r = GLBSceneLoader.linearToSRGB(baseFactor.count > 0 ? baseFactor[0] : 1.0)
                let g = GLBSceneLoader.linearToSRGB(baseFactor.count > 1 ? baseFactor[1] : 1.0)
                let b = GLBSceneLoader.linearToSRGB(baseFactor.count > 2 ? baseFactor[2] : 1.0)
                scnMat.diffuse.contents = NSColor(srgbRed: r, green: g, blue: b, alpha: alphaFactor)
                if alphaFactor < 0.999 {
                    scnMat.transparency = alphaFactor
                }
            }

            let roughnessFactor = pbr?.roughnessFactor ?? 1.0
            let metallicFactor = pbr?.metallicFactor ?? 1.0

            if let mrTexInfo = pbr?.metallicRoughnessTexture,
               let mrTex = try decodeTexture(index: mrTexInfo.index) {
                let split = extractMetallicRoughnessChannels(
                    textureIndex: mrTexInfo.index,
                    source: mrTex.cgImage,
                    roughnessFactor: roughnessFactor,
                    metallicFactor: metallicFactor
                )
                if let roughImg = split.roughness {
                    scnMat.roughness.contents = roughImg
                    applySampler(mrTex.sampler, to: scnMat.roughness)
                } else {
                    scnMat.roughness.contents = NSNumber(value: roughnessFactor)
                }
                if let metalImg = split.metalness {
                    scnMat.metalness.contents = metalImg
                    applySampler(mrTex.sampler, to: scnMat.metalness)
                } else {
                    scnMat.metalness.contents = NSNumber(value: metallicFactor)
                }
            } else {
                scnMat.roughness.contents = NSNumber(value: roughnessFactor)
                scnMat.metalness.contents = NSNumber(value: metallicFactor)
            }

            if let normInfo = gMat.normalTexture,
               let normTex = try decodeTexture(index: normInfo.index) {
                scnMat.normal.contents = normTex.cgImage
                scnMat.normal.intensity = CGFloat(normInfo.scale ?? 1.0)
                applySampler(normTex.sampler, to: scnMat.normal)
            }

            if let occInfo = gMat.occlusionTexture,
               let occTex = try decodeTexture(index: occInfo.index) {
                scnMat.ambientOcclusion.contents = occTex.cgImage
                scnMat.ambientOcclusion.intensity = CGFloat(occInfo.strength ?? 1.0)
                applySampler(occTex.sampler, to: scnMat.ambientOcclusion)
            }

            if let emitInfo = gMat.emissiveTexture,
               let emitTex = try decodeTexture(index: emitInfo.index) {
                scnMat.emission.contents = emitTex.image
                applySampler(emitTex.sampler, to: scnMat.emission)
            } else if let ef = gMat.emissiveFactor, ef.count >= 3 {
                let er = GLBSceneLoader.linearToSRGB(ef[0])
                let eg = GLBSceneLoader.linearToSRGB(ef[1])
                let eb = GLBSceneLoader.linearToSRGB(ef[2])
                if er > 0.0005 || eg > 0.0005 || eb > 0.0005 {
                    scnMat.emission.contents = NSColor(srgbRed: er, green: eg, blue: eb, alpha: 1.0)
                }
            }

            switch gMat.alphaMode ?? "OPAQUE" {
            case "BLEND":
                scnMat.blendMode = .alpha
                scnMat.transparencyMode = .aOne
                scnMat.writesToDepthBuffer = false
            case "MASK":
                let cutoff = gMat.alphaCutoff ?? 0.5
                scnMat.blendMode = .alpha
                scnMat.transparencyMode = .aOne
                scnMat.shaderModifiers = [
                    .fragment: String(format: "if (_output.color.a < %.4f) { discard_fragment(); }", cutoff)
                ]
            default:
                scnMat.blendMode = .alpha
                scnMat.writesToDepthBuffer = true
            }

            templateMaterials[matIdx] = scnMat
            return scnMat
        }

        private func cloneMaterial(_ source: SCNMaterial) -> SCNMaterial {
            (source.copy() as? SCNMaterial) ?? source
        }

        private struct DecodedTexture {
            let image: NSImage
            let cgImage: CGImage
            let sampler: GLTFSampler?
        }

        private func decodeTexture(index: Int) throws -> DecodedTexture? {
            let textures = doc.textures ?? []
            guard index >= 0, index < textures.count else {
                throw GLBLoaderError.invalidBufferAccess("texture index \(index) out of range")
            }
            let tex = textures[index]
            guard let imgIdx = tex.source else { return nil }
            let cgImage = try decodeImage(index: imgIdx)
            let nsImage = NSImage(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
            let samplers = doc.samplers ?? []
            let sampler: GLTFSampler? = tex.sampler.flatMap { ($0 >= 0 && $0 < samplers.count) ? samplers[$0] : nil }
            return DecodedTexture(image: nsImage, cgImage: cgImage, sampler: sampler)
        }

        private func decodeImage(index: Int) throws -> CGImage {
            if let cached = decodedImages[index] {
                return cached
            }

            let images = doc.images ?? []
            guard index >= 0, index < images.count else {
                throw GLBLoaderError.invalidBufferAccess("image index \(index) out of range")
            }
            let img = images[index]
            let imageData: Data
            if let bvIdx = img.bufferView {
                imageData = try sliceBufferView(index: bvIdx)
            } else if let uri = img.uri,
                      let commaIdx = uri.firstIndex(of: ","),
                      uri.hasPrefix("data:"),
                      let decoded = Data(base64Encoded: String(uri[uri.index(after: commaIdx)...])) {
                imageData = decoded
            } else {
                throw GLBLoaderError.invalidBufferAccess("image \(index) has neither bufferView nor embedded data URI")
            }

            guard let nsImage = NSImage(data: imageData) else {
                throw GLBLoaderError.unsupportedFormat("NSImage failed to decode embedded image \(index)")
            }
            let cgImg = nsImage.cgImage(forProposedRect: nil, context: nil, hints: nil)
                ?? NSBitmapImageRep(data: imageData)?.cgImage
            guard let finalCG = cgImg else {
                throw GLBLoaderError.unsupportedFormat("CGImage missing for embedded image \(index)")
            }

            decodedImages[index] = finalCG
            return finalCG
        }

        /// Extracts glTF `metallicRoughnessTexture` Green channel -> `roughness` and
        /// Blue channel -> `metalness` as 8-bit grayscale `CGImage`s via `CGContext`.
        private func extractMetallicRoughnessChannels(
            textureIndex: Int,
            source: CGImage,
            roughnessFactor: Float,
            metallicFactor: Float
        ) -> (roughness: CGImage?, metalness: CGImage?) {
            let imageIndex = doc.textures?[textureIndex].source ?? textureIndex
            let key = MRCacheKey(
                imageIndex: imageIndex,
                roughnessFactorBits: roughnessFactor.bitPattern,
                metallicFactorBits: metallicFactor.bitPattern
            )
            if let cached = splitMRCache[key] {
                return cached
            }

            let w = source.width
            let h = source.height
            guard w > 0, h > 0 else { return (nil, nil) }

            let rgbSpace = CGColorSpaceCreateDeviceRGB()
            guard let srcCtx = CGContext(
                data: nil,
                width: w,
                height: h,
                bitsPerComponent: 8,
                bytesPerRow: w * 4,
                space: rgbSpace,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
            ) else {
                return (nil, nil)
            }
            srcCtx.draw(source, in: CGRect(x: 0, y: 0, width: w, height: h))
            guard let srcRaw = srcCtx.data else { return (nil, nil) }

            let graySpace = CGColorSpaceCreateDeviceGray()
            guard let roughCtx = CGContext(
                data: nil,
                width: w,
                height: h,
                bitsPerComponent: 8,
                bytesPerRow: w,
                space: graySpace,
                bitmapInfo: CGImageAlphaInfo.none.rawValue
            ),
            let metalCtx = CGContext(
                data: nil,
                width: w,
                height: h,
                bitsPerComponent: 8,
                bytesPerRow: w,
                space: graySpace,
                bitmapInfo: CGImageAlphaInfo.none.rawValue
            ),
            let roughRaw = roughCtx.data,
            let metalRaw = metalCtx.data else {
                return (nil, nil)
            }

            let srcPtr = srcRaw.assumingMemoryBound(to: UInt8.self)
            let roughPtr = roughRaw.assumingMemoryBound(to: UInt8.self)
            let metalPtr = metalRaw.assumingMemoryBound(to: UInt8.self)

            let rClamp = max(0.0, min(1.0, roughnessFactor))
            let mClamp = max(0.0, min(1.0, metallicFactor))
            let pixelCount = w * h

            for i in 0..<pixelCount {
                let g = srcPtr[i * 4 + 1] // glTF roughness = Green channel
                let b = srcPtr[i * 4 + 2] // glTF metalness = Blue channel
                roughPtr[i] = UInt8(clamping: Int((Float(g) * rClamp).rounded()))
                metalPtr[i] = UInt8(clamping: Int((Float(b) * mClamp).rounded()))
            }

            let result = (roughCtx.makeImage(), metalCtx.makeImage())
            splitMRCache[key] = result
            return result
        }

        private func applySampler(_ sampler: GLTFSampler?, to prop: SCNMaterialProperty) {
            // glTF defaults to REPEAT (10497) when wrapS/wrapT or sampler are omitted.
            prop.wrapS = mapWrapMode(sampler?.wrapS ?? 10497)
            prop.wrapT = mapWrapMode(sampler?.wrapT ?? 10497)
            prop.magnificationFilter = (sampler?.magFilter == 9728) ? .nearest : .linear
            switch sampler?.minFilter {
            case 9728, 9984, 9986:
                prop.minificationFilter = .nearest
            default:
                prop.minificationFilter = .linear
            }
            prop.mipFilter = .linear
        }

        private func mapWrapMode(_ gltfWrap: Int) -> SCNWrapMode {
            switch gltfWrap {
            case 33071: return .clamp
            case 33648: return .mirror
            default: return .repeat
            }
        }

        // MARK: - Buffer / Accessor Helpers

        private struct AccessorSlice {
            let data: Data
            let count: Int
        }

        private func sliceBufferView(index: Int) throws -> Data {
            let bvs = doc.bufferViews ?? []
            guard index >= 0, index < bvs.count else {
                throw GLBLoaderError.invalidBufferAccess("bufferView index \(index) out of range")
            }
            let bv = bvs[index]
            let start = bv.byteOffset ?? 0
            let end = start + bv.byteLength
            guard start >= 0, end <= binData.count else {
                throw GLBLoaderError.invalidBufferAccess("bufferView \(index) bounds \(start)..<\(end) exceed BIN size \(binData.count)")
            }
            return binData.subdata(in: start..<end)
        }

        private func extractTightAccessorData(
            accessorIndex: Int,
            expectedType: String,
            expectedComponentType: Int
        ) throws -> AccessorSlice {
            let accessors = doc.accessors ?? []
            let bvs = doc.bufferViews ?? []
            guard accessorIndex >= 0, accessorIndex < accessors.count else {
                throw GLBLoaderError.invalidBufferAccess("accessor \(accessorIndex) out of range")
            }
            let acc = accessors[accessorIndex]
            guard acc.type == expectedType else {
                throw GLBLoaderError.unsupportedFormat("accessor \(accessorIndex) type \(acc.type), expected \(expectedType)")
            }
            guard acc.componentType == expectedComponentType else {
                throw GLBLoaderError.unsupportedFormat("accessor \(accessorIndex) componentType \(acc.componentType), expected \(expectedComponentType)")
            }
            guard let bvIdx = acc.bufferView, bvIdx >= 0, bvIdx < bvs.count else {
                throw GLBLoaderError.invalidBufferAccess("accessor \(accessorIndex) missing valid bufferView")
            }

            let elemSize = componentByteSize(acc.componentType) * componentCount(acc.type)
            let bv = bvs[bvIdx]
            let bvOffset = bv.byteOffset ?? 0
            let accOffset = acc.byteOffset ?? 0
            let baseOffset = bvOffset + accOffset
            let stride = bv.byteStride ?? elemSize
            guard stride >= elemSize else {
                throw GLBLoaderError.invalidBufferAccess("accessor \(accessorIndex) stride \(stride) < element size \(elemSize)")
            }

            let count = acc.count
            guard count >= 0 else {
                throw GLBLoaderError.invalidBufferAccess("negative accessor count")
            }
            if count == 0 {
                return AccessorSlice(data: Data(), count: 0)
            }

            let neededEnd = baseOffset + (count - 1) * stride + elemSize
            guard baseOffset >= 0, neededEnd <= binData.count else {
                throw GLBLoaderError.invalidBufferAccess("accessor \(accessorIndex) range \(baseOffset)..<\(neededEnd) exceeds BIN size \(binData.count)")
            }

            if stride == elemSize {
                return AccessorSlice(data: binData.subdata(in: baseOffset..<(baseOffset + count * elemSize)), count: count)
            }

            var packed = Data(capacity: count * elemSize)
            for i in 0..<count {
                let elemStart = baseOffset + i * stride
                packed.append(binData.subdata(in: elemStart..<(elemStart + elemSize)))
            }
            return AccessorSlice(data: packed, count: count)
        }

        private func readIndexArrayUInt32(primitive prim: GLTFPrimitive, vertexCount: Int) throws -> [UInt32] {
            guard let idxAccIdx = prim.indices else {
                return (0..<vertexCount).map { UInt32($0) }
            }
            let accessors = doc.accessors ?? []
            guard idxAccIdx >= 0, idxAccIdx < accessors.count else {
                throw GLBLoaderError.invalidBufferAccess("index accessor \(idxAccIdx) out of range")
            }
            let acc = accessors[idxAccIdx]
            let slice = try extractTightAccessorData(
                accessorIndex: idxAccIdx,
                expectedType: "SCALAR",
                expectedComponentType: acc.componentType
            )

            var out: [UInt32] = []
            out.reserveCapacity(slice.count)
            slice.data.withUnsafeBytes { raw in
                switch acc.componentType {
                case 5121:
                    for i in 0..<slice.count {
                        out.append(UInt32(raw[i]))
                    }
                case 5123:
                    for i in 0..<slice.count {
                        let b0 = UInt16(raw[i * 2])
                        let b1 = UInt16(raw[i * 2 + 1]) << 8
                        out.append(UInt32(b0 | b1))
                    }
                case 5125:
                    for i in 0..<slice.count {
                        let o = i * 4
                        let b0 = UInt32(raw[o])
                        let b1 = UInt32(raw[o + 1]) << 8
                        let b2 = UInt32(raw[o + 2]) << 16
                        let b3 = UInt32(raw[o + 3]) << 24
                        out.append(b0 | b1 | b2 | b3)
                    }
                default:
                    break
                }
            }
            return out
        }

        private func componentByteSize(_ componentType: Int) -> Int {
            switch componentType {
            case 5120, 5121: return 1
            case 5122, 5123: return 2
            case 5125, 5126: return 4
            default: return 0
            }
        }

        private func componentCount(_ type: String) -> Int {
            switch type {
            case "SCALAR": return 1
            case "VEC2": return 2
            case "VEC3": return 3
            case "VEC4", "MAT2": return 4
            case "MAT3": return 9
            case "MAT4": return 16
            default: return 0
            }
        }
    }

    // MARK: - Math / Binary Helpers

    private static func linearToSRGB(_ c: Float) -> CGFloat {
        let clamped = max(Float(0.0), min(Float(1.0), c))
        if clamped <= 0.0031308 {
            return CGFloat(clamped * 12.92)
        }
        return CGFloat(1.055 * pow(Double(clamped), 1.0 / 2.4) - 0.055)
    }

    private static func readUInt32LE(_ data: Data, at offset: Int) -> UInt32 {
        data.withUnsafeBytes { raw in
            let b0 = UInt32(raw[offset])
            let b1 = UInt32(raw[offset + 1]) << 8
            let b2 = UInt32(raw[offset + 2]) << 16
            let b3 = UInt32(raw[offset + 3]) << 24
            return b0 | b1 | b2 | b3
        }
    }

    private static func readFloat32LE(_ raw: UnsafeRawBufferPointer, at offset: Int) -> Float {
        let b0 = UInt32(raw[offset])
        let b1 = UInt32(raw[offset + 1]) << 8
        let b2 = UInt32(raw[offset + 2]) << 16
        let b3 = UInt32(raw[offset + 3]) << 24
        return Float(bitPattern: b0 | b1 | b2 | b3)
    }
}

// MARK: - glTF 2.0 JSON Codable Schema

private struct GLTFDocument: Decodable {
    let scene: Int?
    let scenes: [GLTFScene]?
    let nodes: [GLTFNode]?
    let meshes: [GLTFMesh]?
    let accessors: [GLTFAccessor]?
    let bufferViews: [GLTFBufferView]?
    let materials: [GLTFMaterial]?
    let textures: [GLTFTexture]?
    let samplers: [GLTFSampler]?
    let images: [GLTFImage]?
    let extensionsRequired: [String]?
}

private struct GLTFScene: Decodable {
    let name: String?
    let nodes: [Int]?
}

private struct GLTFNode: Decodable {
    let name: String?
    let mesh: Int?
    let children: [Int]?
    let translation: [Float]?
    let rotation: [Float]?
    let scale: [Float]?
    let matrix: [Float]?
}

private struct GLTFMesh: Decodable {
    let name: String?
    let primitives: [GLTFPrimitive]
}

private struct GLTFPrimitive: Decodable {
    let attributes: [String: Int]
    let indices: Int?
    let material: Int?
    let mode: Int?
}

private struct GLTFAccessor: Decodable {
    let bufferView: Int?
    let byteOffset: Int?
    let componentType: Int
    let count: Int
    let type: String
}

private struct GLTFBufferView: Decodable {
    let buffer: Int?
    let byteOffset: Int?
    let byteLength: Int
    let byteStride: Int?
}

private struct GLTFMaterial: Decodable {
    let name: String?
    let pbrMetallicRoughness: GLTFMetallicRoughness?
    let normalTexture: GLTFNormalTextureInfo?
    let occlusionTexture: GLTFOcclusionTextureInfo?
    let emissiveTexture: GLTFTextureInfo?
    let emissiveFactor: [Float]?
    let alphaMode: String?
    let alphaCutoff: Float?
    let doubleSided: Bool?
}

private struct GLTFMetallicRoughness: Decodable {
    let baseColorFactor: [Float]?
    let baseColorTexture: GLTFTextureInfo?
    let metallicFactor: Float?
    let roughnessFactor: Float?
    let metallicRoughnessTexture: GLTFTextureInfo?
}

private struct GLTFTextureInfo: Decodable {
    let index: Int
    let texCoord: Int?
}

private struct GLTFNormalTextureInfo: Decodable {
    let index: Int
    let texCoord: Int?
    let scale: Float?
}

private struct GLTFOcclusionTextureInfo: Decodable {
    let index: Int
    let texCoord: Int?
    let strength: Float?
}

private struct GLTFTexture: Decodable {
    let sampler: Int?
    let source: Int?
}

private struct GLTFSampler: Decodable {
    let magFilter: Int?
    let minFilter: Int?
    let wrapS: Int?
    let wrapT: Int?
}

private struct GLTFImage: Decodable {
    let bufferView: Int?
    let mimeType: String?
    let uri: String?
}
