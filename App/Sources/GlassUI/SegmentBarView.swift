import SwiftUI

/// Bar progress yang menampilkan tiap koneksi sebagai potongan sendiri pada lintasan, sehingga
/// terlihat bagian mana dari berkas yang sedang diisi. Tanpa segmen, jatuh ke bar biasa.
public struct SegmentBarView: View {
    private let segments: [SegmentModel]
    private let total: UInt64?
    private let fraction: Double?
    private let status: DownloadStatus

    public init(segments: [SegmentModel], total: UInt64?, fraction: Double?, status: DownloadStatus) {
        self.segments = segments
        self.total = total
        self.fraction = fraction
        self.status = status
    }

    public var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(.primary.opacity(0.12))
                content(width: proxy.size.width)
            }
            .clipShape(Capsule())
        }
        .frame(height: GlassMetrics.barHeight)
        .animation(GlassMotion.spring, value: segments)
        .animation(GlassMotion.spring, value: fraction)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Progress")
        .accessibilityValue(fraction.map { Formatting.percent(fraction: $0) } ?? "Unknown")
    }

    @ViewBuilder
    private func content(width: CGFloat) -> some View {
        if let total, !segments.isEmpty {
            let fills = SegmentLayout.fills(segments: segments, total: total)
            ForEach(fills, id: \.index) { fill in
                Rectangle()
                    .fill(status.tint.opacity(fill.index.isMultiple(of: 2) ? 1 : 0.72))
                    .frame(width: max(0, width * (fill.filledEnd - fill.trackStart)))
                    .offset(x: width * fill.trackStart)
            }
            // Pemisah tipis di batas antar segmen.
            ForEach(fills.dropFirst(), id: \.index) { fill in
                Rectangle()
                    .fill(.background.opacity(0.7))
                    .frame(width: 1)
                    .offset(x: width * fill.trackStart)
            }
        } else if let fraction {
            Rectangle()
                .fill(status.tint)
                .frame(width: width * fraction)
        } else if status == .downloading {
            ProgressView().progressViewStyle(.linear).controlSize(.small)
        }
    }
}
