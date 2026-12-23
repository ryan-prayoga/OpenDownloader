import CoreBridge
import Foundation
import GlassUI

/// Satu unduhan di UI, dengan snapshot dan host sumber.
struct DownloadItem: Identifiable, Equatable {
    let sourceHost: String?
    let snapshot: DownloadSnapshot
    /// Tautan asalnya; `nil` setelah aplikasi dibuka ulang, karena riwayat tidak menyimpan URL (bisa berisi token).
    let sourceURL: URL?
    /// Disimpan, bukan dihitung: keduanya dibaca untuk setiap unduhan pada setiap pembaruan daftar.
    let title: String
    let category: DownloadCategory

    init(sourceHost: String?, snapshot: DownloadSnapshot, sourceURL: URL? = nil) {
        self.sourceHost = sourceHost
        self.snapshot = snapshot
        self.sourceURL = sourceURL
        title = (snapshot.destPath as NSString).lastPathComponent
        category = .classify(fileName: title)
    }

    var id: UInt64 { snapshot.id }

    /// Unduhan yang sama dengan berkas di `path`.
    func moved(to path: String) -> DownloadItem {
        var snapshot = snapshot
        snapshot.destPath = path
        return DownloadItem(sourceHost: sourceHost, snapshot: snapshot, sourceURL: sourceURL)
    }

    /// `isDirectory` harus disebut; tanpanya URL memeriksa berkasnya di disk setiap kali dibuat.
    var destination: URL { URL(fileURLWithPath: snapshot.destPath, isDirectory: false) }

    var cardModel: DownloadCardModel {
        DownloadCardModel(
            id: id, title: title, host: sourceHost, status: snapshot.state.cardStatus,
            phase: snapshot.phase?.cardPhase,
            totalBytes: snapshot.totalBytes, downloadedBytes: snapshot.downloadedBytes,
            speedBytesPerSecond: snapshot.speedBytesPerSec,
            errorMessage: snapshot.errorMessage)
    }
}

extension CoreBridge.DownloadPhase {
    var cardPhase: GlassUI.DownloadPhase {
        switch self {
        case .preparing: .preparing
        case .transferringSource: .transferringSource
        case .processing: .processing
        }
    }
}

extension DownloadState {
    var cardStatus: DownloadStatus {
        switch self {
        case .downloading: .downloading
        case .paused: .paused
        case .completed: .completed
        case .failed: .failed
        case .cancelled: .cancelled
        }
    }
}
