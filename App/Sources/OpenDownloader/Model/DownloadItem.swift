import CoreBridge
import Foundation
import GlassUI

/// Satu unduhan di UI, dengan snapshot dan host sumber.
struct DownloadItem: Identifiable, Equatable {
    let sourceHost: String?
    var snapshot: DownloadSnapshot

    var id: UInt64 { snapshot.id }
    var title: String { destination.lastPathComponent }
    var category: DownloadCategory { .classify(fileName: title) }
    var destination: URL { URL(fileURLWithPath: snapshot.destPath) }

    var cardModel: DownloadCardModel {
        DownloadCardModel(
            id: id, title: title, host: sourceHost, status: snapshot.state.cardStatus,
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
