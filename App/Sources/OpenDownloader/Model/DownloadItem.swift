import CoreBridge
import Foundation
import GlassUI

/// Satu unduhan di UI: snapshot dari engine ditambah informasi yang hanya diketahui aplikasi
/// (URL asli, nama tampilan, riwayat kecepatan).
struct DownloadItem: Identifiable, Equatable {
    let url: URL
    let title: String
    var snapshot: DownloadSnapshot
    var speedHistory: [Double] = []

    var id: UInt64 { snapshot.id }
    var category: DownloadCategory { .classify(fileName: title) }
    var destination: URL { URL(fileURLWithPath: snapshot.destPath) }

    var cardModel: DownloadCardModel {
        DownloadCardModel(
            id: id, title: title, host: url.host(percentEncoded: false), status: snapshot.state.cardStatus,
            totalBytes: snapshot.totalBytes, downloadedBytes: snapshot.downloadedBytes,
            speedBytesPerSecond: snapshot.speedBytesPerSec,
            segments: snapshot.segments.map {
                SegmentModel(start: $0.startByte, length: $0.lengthBytes, done: $0.doneBytes)
            },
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
