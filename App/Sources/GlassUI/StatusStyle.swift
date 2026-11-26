import SwiftUI

extension DownloadStatus {
    public var label: LocalizedStringKey {
        switch self {
        case .downloading: "Downloading"
        case .paused: "Paused"
        case .completed: "Completed"
        case .failed: "Failed"
        case .cancelled: "Cancelled"
        }
    }

    public var symbolName: String {
        switch self {
        case .downloading: "arrow.down.circle.fill"
        case .paused: "pause.circle.fill"
        case .completed: "checkmark.circle.fill"
        case .failed: "exclamationmark.triangle.fill"
        case .cancelled: "xmark.circle.fill"
        }
    }

    /// Warna semantik; teks tetap memakai `.primary`/`.secondary` agar kontras terjaga di atas kaca.
    public var tint: Color {
        switch self {
        case .downloading: .accentColor
        case .paused: .orange
        case .completed: .green
        case .failed: .red
        case .cancelled: .gray
        }
    }
}

/// Lencana status kecil: ikon berwarna dan teks.
public struct StatusBadge: View {
    private let status: DownloadStatus

    public init(_ status: DownloadStatus) { self.status = status }

    public var body: some View {
        Label {
            Text(status.label).foregroundStyle(.secondary)
        } icon: {
            Image(systemName: status.symbolName).foregroundStyle(status.tint)
        }
        .font(.callout)
        .labelStyle(.titleAndIcon)
    }
}
