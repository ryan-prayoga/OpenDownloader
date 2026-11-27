import SwiftUI

/// Bar progres biasa. Tanpa ukuran total, bergerak tak tentu selama mengunduh.
public struct ProgressBarView: View {
    private let fraction: Double?
    private let status: DownloadStatus

    public init(fraction: Double?, status: DownloadStatus) {
        self.fraction = fraction
        self.status = status
    }

    public var body: some View {
        Group {
            if let fraction {
                ProgressView(value: status == .completed ? 1 : fraction)
            } else if status == .downloading {
                ProgressView()
            } else {
                ProgressView(value: status == .completed ? 1 : 0)
            }
        }
        .progressViewStyle(.linear)
        .tint(status.tint)
        .accessibilityLabel("Progress")
    }
}
