import CoreBridge
import Foundation

/// Metadata riwayat yang tetap berguna setelah tugas engine selesai.
struct CompletedDownload: Codable {
    let path: String
    let sourceHost: String?
    let totalBytes: UInt64?
    let downloadedBytes: UInt64
    /// `nil` di riwayat lama; dibaca sebagai tidak disembunyikan.
    let hiddenFromMenu: Bool?

    init(_ item: DownloadItem, hiddenFromMenu: Bool = false) {
        self.hiddenFromMenu = hiddenFromMenu ? true : nil
        path = item.snapshot.destPath
        sourceHost = item.sourceHost
        totalBytes = item.snapshot.totalBytes
        downloadedBytes = item.snapshot.downloadedBytes
    }

    func item(id: UInt64) -> DownloadItem {
        DownloadItem(
            sourceHost: sourceHost,
            snapshot: DownloadSnapshot(
                id: id, destPath: path, state: .completed, totalBytes: totalBytes,
                downloadedBytes: downloadedBytes, speedBytesPerSec: 0,
                segments: [], errorMessage: nil))
    }
}
