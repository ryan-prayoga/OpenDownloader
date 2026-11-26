import CoreBridge

/// Angka untuk Dock: persentase gabungan dan lencana jumlah unduhan aktif.
enum DockProgress {
    /// Byte terunduh dibagi total, hanya dari unduhan aktif yang ukurannya diketahui; `nil` kalau tidak ada.
    static func fraction(items: [DownloadItem]) -> Double? {
        var done: UInt64 = 0
        var total: UInt64 = 0
        for item in items where item.snapshot.state == .downloading {
            guard let size = item.snapshot.totalBytes, size > 0 else { continue }
            done += min(item.snapshot.downloadedBytes, size)
            total += size
        }
        return total > 0 ? Double(done) / Double(total) : nil
    }

    static func badge(items: [DownloadItem]) -> String {
        let active = items.filter { $0.snapshot.state == .downloading }.count
        return active > 0 ? "\(active)" : ""
    }
}
