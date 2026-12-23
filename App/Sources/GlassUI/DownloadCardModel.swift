import Foundation

public enum DownloadStatus: Equatable, Hashable, Sendable {
    case downloading, paused, completed, failed, cancelled
}

/// Tahap di dalam `.downloading` yang tidak tergambar oleh jumlah byte. `nil` berarti transfer biasa.
public enum DownloadPhase: Equatable, Sendable {
    /// Mengambil info video; belum ada byte.
    case preparing
    /// Menerima audio sumber yang nanti di-encode ulang, jadi ukuran akhirnya lain.
    case transferringSource
    /// Semua byte sudah diterima; berkasnya sedang dikonversi atau digabung.
    case processing
}

/// Data satu kartu unduhan. Netral terhadap engine supaya GlassUI bisa dipakai dan dites sendiri.
public struct DownloadCardModel: Identifiable, Equatable, Sendable {
    public var id: UInt64
    public var title: String
    /// Host sumber, mis. "example.com".
    public var host: String?
    public var status: DownloadStatus
    public var phase: DownloadPhase?
    public var totalBytes: UInt64?
    public var downloadedBytes: UInt64
    public var speedBytesPerSecond: UInt64
    public var errorMessage: String?

    public init(
        id: UInt64, title: String, host: String? = nil, status: DownloadStatus,
        phase: DownloadPhase? = nil, totalBytes: UInt64? = nil, downloadedBytes: UInt64 = 0, speedBytesPerSecond: UInt64 = 0,
        errorMessage: String? = nil
    ) {
        self.id = id
        self.title = title
        self.host = host
        self.status = status
        self.phase = status == .downloading ? phase : nil
        self.totalBytes = totalBytes
        self.downloadedBytes = downloadedBytes
        self.speedBytesPerSecond = speedBytesPerSecond
        self.errorMessage = errorMessage
    }

    /// Nama tahap tanpa kemajuan terukur, atau `nil` selama byte mengalir.
    public var activity: String? {
        switch phase {
        case .preparing: "Preparing…"
        case .processing: title.lowercased().hasSuffix(".mp3") ? "Converting to MP3…" : "Finishing…"
        case .transferringSource, nil: nil
        }
    }

    /// 0...1, `nil` kalau ukuran total tidak diketahui atau tahapnya tidak terukur.
    public var fraction: Double? {
        guard activity == nil else { return nil }
        return Formatting.fraction(downloaded: downloadedBytes, total: totalBytes)
    }

    /// "32 sec left", atau `nil` kalau sedang tidak mengunduh atau sisanya tidak bisa diperkirakan.
    public var timeRemaining: String? {
        guard status == .downloading, activity == nil, let totalBytes else { return nil }
        let remaining = totalBytes > downloadedBytes ? totalBytes - downloadedBytes : 0
        return Formatting.eta(remainingBytes: remaining, bytesPerSecond: speedBytesPerSecond)
            .map { "\($0) left" }
    }

    /// "3.4 GB of 4.6 GB"; setelah selesai hanya ukuran akhirnya.
    public func sizeText(locale: Locale = .current) -> String {
        let received = Formatting.bytes(downloadedBytes, locale: locale)
        guard let totalBytes else { return received }
        let total = Formatting.bytes(totalBytes, locale: locale)
        if status == .completed { return total }
        return phase == .transferringSource ? "\(received) of \(total) source audio" : "\(received) of \(total)"
    }

    /// Baris keterangan di bawah progress bar.
    public func detail(locale: Locale = .current) -> String {
        let size = sizeText(locale: locale)

        switch status {
        case .downloading:
            if let activity { return activity }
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
