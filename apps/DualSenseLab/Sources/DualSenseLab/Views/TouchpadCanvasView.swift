import CDualSenseCore
import SwiftUI

/// Interactive 1920x1080 DualSense capacitive touchpad zoom canvas refreshed at 60-120 FPS.
public struct TouchpadCanvasView: View, Equatable {
    public let visualState: HighSpeedVisualState
    public var onClearTouchpad: () -> Void

    public static func == (lhs: TouchpadCanvasView, rhs: TouchpadCanvasView) -> Bool {
        lhs.visualState === rhs.visualState
    }

    private let cyanColor = Color(red: 0.0, green: 0.92, blue: 1.0)
    private let magentaColor = Color(red: 1.0, green: 0.18, blue: 0.86)

    public init(
        visualState: HighSpeedVisualState,
        telemetry: LiveTelemetry? = nil,
        onClear: @escaping () -> Void = {}
    ) {
        _ = telemetry
        self.visualState = visualState
        self.onClearTouchpad = onClear
    }

    public init(
        visualState: HighSpeedVisualState,
        telemetry: LiveTelemetry? = nil,
        onClearTouchpad: @escaping () -> Void
    ) {
        _ = telemetry
        self.visualState = visualState
        self.onClearTouchpad = onClearTouchpad
    }

    public var body: some View {
        TimelineView(.animation) { timeline in
            let now = timeline.date.timeIntervalSinceReferenceDate
            let snap = readSnapshot()

            VStack(alignment: .leading, spacing: 10) {
                headerBar(clicked: snap.clicked)

                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(
                            LinearGradient(
                                colors: [
                                    Color(red: 0.045, green: 0.058, blue: 0.095),
                                    Color(red: 0.024, green: 0.031, blue: 0.055),
                                ],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )

                    Canvas { ctx, size in
                        drawSensorGrid(in: &ctx, size: size)
                        drawInkTrails(
                            in: &ctx,
                            size: size,
                            trails: snap.trails,
                            stroke0: snap.stroke0,
                            stroke1: snap.stroke1
                        )

                        if snap.t0.active {
                            drawFingerReticle(
                                in: &ctx,
                                size: size,
                                point: snap.t0,
                                label: "F1",
                                color: cyanColor,
                                time: now
                            )
                        }
                        if snap.t1.active {
                            drawFingerReticle(
                                in: &ctx,
                                size: size,
                                point: snap.t1,
                                label: "F2",
                                color: magentaColor,
                                time: now
                            )
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

                    // Subtle prompt when surface is clean and untouched
                    if !snap.t0.active && !snap.t1.active && snap.trails.isEmpty && snap.stroke0.isEmpty && snap.stroke1.isEmpty {
                        VStack(spacing: 4) {
                            Image(systemName: "hand.draw.fill")
                                .font(.system(size: 20, weight: .medium))
                                .foregroundStyle(.white.opacity(0.28))
                            Text("Draw on DualSense Touchpad (2-Finger Multitouch)")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(.white.opacity(0.36))
                        }
                        .allowsHitTesting(false)
                    }
                }
                .aspectRatio(1920.0 / 1080.0, contentMode: .fit)
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(
                            snap.clicked
                                ? cyanColor.opacity(0.92)
                                : Color.white.opacity(0.14),
                            lineWidth: snap.clicked ? 2.2 : 1.0
                        )
                        .shadow(color: snap.clicked ? cyanColor.opacity(0.45) : .clear, radius: 10)
                )

                footerReadout(t0: snap.t0, t1: snap.t1)
            }
            .padding(12)
            .background(
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .fill(.ultraThinMaterial)
                    .overlay(
                        RoundedRectangle(cornerRadius: 18, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.12), lineWidth: 1)
                    )
            )
        }
    }

    // MARK: - Subviews

    private func headerBar(clicked: Bool) -> some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: "rectangle.and.hand.point.up.left.filled")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(cyanColor)
                Text("TOUCHPAD · 1920×1080")
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.92))
            }

            Spacer()

            // Physical Touchpad Click State Badge
            HStack(spacing: 5) {
                Circle()
                    .fill(clicked ? cyanColor : Color.white.opacity(0.25))
                    .frame(width: 7, height: 7)
                    .shadow(color: clicked ? cyanColor : .clear, radius: 5)
                Text(clicked ? "CLICKED" : "RELEASED")
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(clicked ? cyanColor : .white.opacity(0.55))
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(
                Capsule()
                    .fill(clicked ? cyanColor.opacity(0.16) : Color.white.opacity(0.06))
                    .overlay(
                        Capsule()
                            .strokeBorder(clicked ? cyanColor.opacity(0.6) : Color.white.opacity(0.1), lineWidth: 1)
                    )
            )

            Button(action: onClearTouchpad) {
                Label("Clear Ink", systemImage: "sparkles.rectangle.stack")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .tint(.cyan)
        }
    }

    private func footerReadout(t0: DsTouchPoint, t1: DsTouchPoint) -> some View {
        HStack(spacing: 12) {
            fingerPill(title: "FINGER 1", point: t0, accent: cyanColor)
            Spacer()
            fingerPill(title: "FINGER 2", point: t1, accent: magentaColor)
        }
    }

    private func fingerPill(title: String, point: DsTouchPoint, accent: Color) -> some View {
        HStack(spacing: 6) {
            Circle()
                .fill(point.active ? accent : Color.white.opacity(0.2))
                .frame(width: 6, height: 6)
            if point.active {
                Text("\(title) #\(point.tracking_id)")
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(accent)
                Text("(\(point.x), \(point.y))")
                    .font(.system(size: 10, weight: .medium, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(.white.opacity(0.88))
            } else {
                Text("\(title) · IDLE")
                    .font(.system(size: 10, weight: .medium, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.42))
            }
        }
    }

    // MARK: - Lock Snapshot

    private struct TouchSnapshot {
        let trails: [[CGPoint]]
        let stroke0: [CGPoint]
        let stroke1: [CGPoint]
        let t0: DsTouchPoint
        let t1: DsTouchPoint
        let clicked: Bool
    }

    private func readSnapshot() -> TouchSnapshot {
        visualState.withLock { vs in
            let input = vs.input
            return TouchSnapshot(
                trails: vs.touchTrails,
                stroke0: vs.activeStroke0,
                stroke1: vs.activeStroke1,
                t0: input.touch.0,
                t1: input.touch.1,
                clicked: (input.buttons & UInt32(DS_BTN_TOUCHPAD)) != 0
            )
        }
    }

    // MARK: - Canvas Drawing

    private func drawSensorGrid(in ctx: inout GraphicsContext, size: CGSize) {
        let cols = 16
        let rows = 9

        var minorGrid = Path()
        for c in 1..<cols {
            let x = size.width * CGFloat(c) / CGFloat(cols)
            minorGrid.move(to: CGPoint(x: x, y: 0))
            minorGrid.addLine(to: CGPoint(x: x, y: size.height))
        }
        for r in 1..<rows {
            let y = size.height * CGFloat(r) / CGFloat(rows)
            minorGrid.move(to: CGPoint(x: 0, y: y))
            minorGrid.addLine(to: CGPoint(x: size.width, y: y))
        }
        ctx.stroke(minorGrid, with: .color(.white.opacity(0.065)), lineWidth: 0.75)

        // Major center crosshair axes
        var axes = Path()
        axes.move(to: CGPoint(x: size.width * 0.5, y: 0))
        axes.addLine(to: CGPoint(x: size.width * 0.5, y: size.height))
        axes.move(to: CGPoint(x: 0, y: size.height * 0.5))
        axes.addLine(to: CGPoint(x: size.width, y: size.height * 0.5))
        ctx.stroke(axes, with: .color(.cyan.opacity(0.16)), lineWidth: 1.0)
    }

    private func drawInkTrails(
        in ctx: inout GraphicsContext,
        size: CGSize,
        trails: [[CGPoint]],
        stroke0: [CGPoint],
        stroke1: [CGPoint]
    ) {
        for trail in trails {
            drawNeonPath(in: &ctx, size: size, points: trail, color: cyanColor, baseWidth: 3.0)
        }
        drawNeonPath(in: &ctx, size: size, points: stroke0, color: cyanColor, baseWidth: 3.4)
        drawNeonPath(in: &ctx, size: size, points: stroke1, color: magentaColor, baseWidth: 3.4)
    }

    private func drawNeonPath(
        in ctx: inout GraphicsContext,
        size: CGSize,
        points: [CGPoint],
        color: Color,
        baseWidth: CGFloat
    ) {
        guard points.count >= 2 else { return }
        var path = Path()
        let start = mapPoint(points[0], size: size)
        path.move(to: start)
        for i in 1..<points.count {
            path.addLine(to: mapPoint(points[i], size: size))
        }

        let styleOuter = StrokeStyle(lineWidth: baseWidth * 3.8, lineCap: .round, lineJoin: .round)
        let styleMid = StrokeStyle(lineWidth: baseWidth * 2.0, lineCap: .round, lineJoin: .round)
        let styleCore = StrokeStyle(lineWidth: baseWidth, lineCap: .round, lineJoin: .round)

        ctx.stroke(path, with: .color(color.opacity(0.20)), style: styleOuter)
        ctx.stroke(path, with: .color(color.opacity(0.45)), style: styleMid)
        ctx.stroke(path, with: .color(.white.opacity(0.95)), style: styleCore)
    }

    private func drawFingerReticle(
        in ctx: inout GraphicsContext,
        size: CGSize,
        point: DsTouchPoint,
        label: String,
        color: Color,
        time: TimeInterval
    ) {
        let p = mapPoint(CGPoint(x: CGFloat(point.x), y: CGFloat(point.y)), size: size)
        let pulse = CGFloat(0.86 + 0.14 * sin(time * 8.5))

        // Full-span crosshair guide lines
        var guide = Path()
        guide.move(to: CGPoint(x: p.x, y: 0))
        guide.addLine(to: CGPoint(x: p.x, y: size.height))
        guide.move(to: CGPoint(x: 0, y: p.y))
        guide.addLine(to: CGPoint(x: size.width, y: p.y))
        ctx.stroke(guide, with: .color(color.opacity(0.35)), style: StrokeStyle(lineWidth: 0.9, dash: [4, 4]))

        // Pulsing outer halo
        let outerR: CGFloat = 17.0 * pulse
        let outerRect = CGRect(x: p.x - outerR, y: p.y - outerR, width: outerR * 2, height: outerR * 2)
        ctx.fill(Path(ellipseIn: outerRect), with: .color(color.opacity(0.22)))
        ctx.stroke(Path(ellipseIn: outerRect), with: .color(color.opacity(0.92)), lineWidth: 1.6)

        // Precision inner dot
        let innerR: CGFloat = 4.2
        let innerRect = CGRect(x: p.x - innerR, y: p.y - innerR, width: innerR * 2, height: innerR * 2)
        ctx.fill(Path(ellipseIn: innerRect), with: .color(.white))

        // Clamped floating coordinate tag
        let text = Text("\(label) #\(point.tracking_id) (\(point.x),\(point.y))")
            .font(.system(size: 10, weight: .bold, design: .monospaced))
            .foregroundColor(.white)
        let resolved = ctx.resolve(text)
        let textSize = resolved.measure(in: size)
        let padX: CGFloat = 6
        let padY: CGFloat = 3
        let boxW = textSize.width + padX * 2
        let boxH = textSize.height + padY * 2

        let rawX = p.x + 14
        let rawY = p.y - boxH - 10
        let clampedX = min(max(6, rawX), max(6, size.width - boxW - 6))
        let clampedY = min(max(6, rawY), max(6, size.height - boxH - 6))

        let pillRect = CGRect(x: clampedX, y: clampedY, width: boxW, height: boxH)
        let pillPath = RoundedRectangle(cornerRadius: 6, style: .continuous).path(in: pillRect)
        ctx.fill(pillPath, with: .color(Color.black.opacity(0.75)))
        ctx.stroke(pillPath, with: .color(color.opacity(0.85)), lineWidth: 1.0)
        ctx.draw(resolved, at: CGPoint(x: pillRect.midX, y: pillRect.midY), anchor: .center)
    }

    private func mapPoint(_ pt: CGPoint, size: CGSize) -> CGPoint {
        let nx = max(0.0, min(1.0, pt.x / 1920.0))
        let ny = max(0.0, min(1.0, pt.y / 1080.0))
        return CGPoint(x: nx * size.width, y: ny * size.height)
    }
}
