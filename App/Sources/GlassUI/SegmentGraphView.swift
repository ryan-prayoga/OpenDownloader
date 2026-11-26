import SwiftUI

/// Rincian per koneksi: satu baris per segmen dengan bar mini, persentase, dan ukuran.
public struct SegmentGraphView: View {
    private let segments: [SegmentModel]
    private let status: DownloadStatus

    public init(segments: [SegmentModel], status: DownloadStatus) {
        self.segments = segments
        self.status = status
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassMetrics.grid) {
            if segments.isEmpty {
                Text("Single connection")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(Array(segments.enumerated()), id: \.offset) { index, segment in
                    row(index: index, segment: segment)
                }
            }
        }
    }

    private func row(index: Int, segment: SegmentModel) -> some View {
        let fraction = Formatting.fraction(downloaded: segment.done, total: segment.length) ?? 0
        return HStack(spacing: 12) {
            Text("#\(index + 1)")
                .font(.caption.weight(.medium))
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .frame(width: 24, alignment: .leading)
            SegmentBarView(
                segments: [SegmentModel(start: 0, length: segment.length, done: segment.done)],
                total: segment.length, fraction: fraction, status: status)
            Text(Formatting.percent(fraction: fraction))
                .font(.caption)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .frame(width: 40, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }
}
