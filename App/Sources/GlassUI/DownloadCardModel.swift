import Foundation

public enum DownloadStatus: Equatable, Hashable, Sendable {
    case downloading, paused, completed, failed, cancelled
}

/// Data satu kartu unduhan. Netral terhadap engine supaya GlassUI bisa dipakai dan dites sendiri.
public struct DownloadCardModel: Identifiable, Equatable, Sendable {
    public var id: UInt64
    public var title: String
    /// Host sumber, mis. "example.com".
    public var host: String?
    public var status: DownloadStatus
    public var totalBytes: UInt64?
    public var downloadedBytes: UInt64
    public var speedBytesPerSecond: UInt64
    public var errorMessage: String?

    public init(
        id: UInt64, title: String, host: String? = nil, status: DownloadStatus,
        totalBytes: UInt64? = nil, downloadedBytes: UInt64 = 0, speedBytesPerSecond: UInt64 = 0,
        errorMessage: String? = nil
    ) {
        self.id = id
        self.title = title
        self.host = host
        self.status = status
        self.totalBytes = totalBytes
        self.downloadedBytes = downloadedBytes
        self.speedBytesPerSecond = speedBytesPerSecond
        self.errorMessage = errorMessage
    }

    /// 0...1, `nil` kalau ukuran total tidak diketahui.
    public var fraction: Double? {
        Formatting.fraction(downloaded: downloadedBytes, total: totalBytes)
    }

    /// "00:00:32 remaining", atau `nil` kalau sedang tidak mengunduh atau sisanya tidak bisa diperkirakan.
    public var timeRemaining: String? {
        guard status == .downloading, let totalBytes else { return nil }
        let remaining = totalBytes > downloadedBytes ? totalBytes - downloadedBytes : 0
        return Formatting.eta(remainingBytes: remaining, bytesPerSecond: speedBytesPerSecond)
            .map { "\($0) remaining" }
    }

    /// "3.4 GB of 4.6 GB"; setelah selesai hanya ukuran akhirnya.
    public func sizeText(locale: Locale = .current) -> String {
        let received = Formatting.bytes(downloadedBytes, locale: locale)
        guard let totalBytes else { return received }
        let total = Formatting.bytes(totalBytes, locale: locale)
        return status == .completed ? total : "\(received) of \(total)"
    }

    /// Baris keterangan di bawah progress bar.
    public func detail(locale: Locale = .current) -> String {
        let size = sizeText(locale: locale)

        switch status {
        case .downloading:
            return timeRemaining.map { "\(size) • \($0)" } ?? size
        case .paused:
            return "\(size) • Paused"
        case .completed:
            return "\(size) • Completed"
        case .failed:
            return errorMessage ?? "Failed"
        case .cancelled:
            return "Cancelled"
        }
    }
}
