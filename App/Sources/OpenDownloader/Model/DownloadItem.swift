import CoreBridge
import Foundation
import GlassUI

/// Satu unduhan di UI: snapshot dari engine ditambah informasi yang hanya diketahui aplikasi
/// (URL asli, nama tampilan).
struct DownloadItem: Identifiable, Equatable {
    let url: URL
    let title: String
    var snapshot: DownloadSnapshot

    var id: UInt64 { snapshot.id }
    var category: DownloadCategory { .classify(fileName: title) }
    var destination: URL { URL(fileURLWithPath: snapshot.destPath) }

    var cardModel: DownloadCardModel {
        DownloadCardModel(
            id: id, title: title, host: url.host(percentEncoded: false), status: snapshot.state.cardStatus,
            totalBytes: snapshot.totalBytes, downloadedBytes: snapshot.downloadedBytes,
            speedBytesPerSecond: snapshot.speedBytesPerSec,
            errorMessage: snapshot.errorMessage)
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
