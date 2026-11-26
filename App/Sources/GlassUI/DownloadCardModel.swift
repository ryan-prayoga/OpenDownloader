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
    public var segments: [SegmentModel]
    public var errorMessage: String?

    public init(
        id: UInt64, title: String, host: String? = nil, status: DownloadStatus,
        totalBytes: UInt64? = nil, downloadedBytes: UInt64 = 0, speedBytesPerSecond: UInt64 = 0,
        segments: [SegmentModel] = [], errorMessage: String? = nil
    ) {
        self.id = id
        self.title = title
        self.host = host
        self.status = status
        self.totalBytes = totalBytes
        self.downloadedBytes = downloadedBytes
        self.speedBytesPerSecond = speedBytesPerSecond
        self.segments = segments
        self.errorMessage = errorMessage
    }

    /// 0...1, `nil` kalau ukuran total tidak diketahui.
    public var fraction: Double? {
        Formatting.fraction(downloaded: downloadedBytes, total: totalBytes)
    }

    /// Baris keterangan di bawah progress bar.
    public func detail(locale: Locale = .current) -> String {
        let received = Formatting.bytes(downloadedBytes, locale: locale)
        let progress = totalBytes.map { "\(received) of \(Formatting.bytes($0, locale: locale))" } ?? received

        switch status {
        case .downloading:
            guard let totalBytes else { return progress }
            let remaining = totalBytes > downloadedBytes ? totalBytes - downloadedBytes : 0
            guard let eta = Formatting.eta(remainingBytes: remaining, bytesPerSecond: speedBytesPerSecond) else {
                return progress
            }
            return "\(progress) • \(eta) remaining"
        case .paused:
            return "\(progress) • Paused"
        case .completed:
            return "\(totalBytes.map { Formatting.bytes($0, locale: locale) } ?? received) • Completed"
        case .failed:
            return errorMessage ?? "Failed"
        case .cancelled:
            return "Cancelled"
        }
    }
}
