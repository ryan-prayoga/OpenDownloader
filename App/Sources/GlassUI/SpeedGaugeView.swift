import SwiftUI

/// Angka kecepatan saat ini dengan grafik garis riwayat di bawahnya.
public struct SpeedGaugeView: View {
    private let samples: [Double]
    private let current: UInt64

    public init(samples: [Double], current: UInt64) {
        self.samples = samples
        self.current = current
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassMetrics.subGrid) {
            Text(Formatting.speed(current))
                .font(.title2.weight(.semibold))
                .monospacedDigit()
                .contentTransition(.numericText())
                .animation(GlassMotion.spring, value: current)

            let samples = samples
            Canvas { context, size in
                let points = Sparkline.points(samples: samples, width: size.width, height: size.height, maxValue: nil)
                guard points.count > 1 else { return }
                var line = Path()
                line.addLines(points)
                var area = line
                area.addLine(to: CGPoint(x: size.width, y: size.height))
                area.addLine(to: CGPoint(x: 0, y: size.height))
                area.closeSubpath()
                context.fill(
                    area,
                    with: .linearGradient(
                        Gradient(colors: [Color.accentColor.opacity(0.35), Color.accentColor.opacity(0)]),
                        startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
                context.stroke(
                    line, with: .color(.accentColor),
                    style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
            }
            .frame(height: 36)
            .accessibilityHidden(true)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Download speed")
        .accessibilityValue(Formatting.speed(current))
    }
}
