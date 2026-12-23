import CoreBridge
import Foundation

@testable import OpenDownloader

/// Pengganti `DownloadEngine` untuk tes store: mencatat panggilan dan memungkinkan tes mengatur snapshot.
final class FakeEngine: DownloadEngineProtocol, @unchecked Sendable {
    private let lock = NSLock()
    private var _specs: [DownloadSpec] = []
    private var _calls: [String] = []
    private var _snapshots: [UInt64: DownloadSnapshot] = [:]
    private var nextID: UInt64 = 1

    var failNextAdd: (any Error)?
    var failPause: (any Error)?
    var failStartIpc: (any Error)?
    private var _ipcHandler: IpcAddHandler?
    var ipcHandler: IpcAddHandler? { lock.withLock { _ipcHandler } }

    var specs: [DownloadSpec] { lock.withLock { _specs } }
    var calls: [String] { lock.withLock { _calls } }

    func addDownload(spec: DownloadSpec) throws -> UInt64 {
        try lock.withLock {
            if let error = failNextAdd {
                failNextAdd = nil
                throw error
            }
            let id = nextID
            nextID += 1
            _specs.append(spec)
            _calls.append("add \(id)")
            _snapshots[id] = DownloadSnapshot(
                id: id, destPath: spec.destPath, state: .downloading, totalBytes: nil, downloadedBytes: 0,
                speedBytesPerSec: 0, segments: [], errorMessage: nil)
            return id
        }
    }

    func restoreDownload(
        spec: DownloadSpec, totalBytes: UInt64?, downloadedBytes: UInt64, resumable: Bool?, error: String?
    ) throws -> UInt64 {
        let id = try addDownload(spec: spec)
        lock.withLock {
            _calls[_calls.count - 1] = "restore \(id)"
            _snapshots[id] = DownloadSnapshot(
                id: id, destPath: spec.destPath, state: error == nil ? .paused : .failed, totalBytes: totalBytes,
                downloadedBytes: downloadedBytes, speedBytesPerSec: 0, segments: [], errorMessage: error,
                resumable: resumable)
        }
        return id
    }

    func pause(id: UInt64) throws {
        try lock.withLock {
            if let error = failPause { throw error }
            _calls.append("pause \(id)")
        }
    }

    func startIpc(socketPath: String, handler: IpcAddHandler) throws {
        try lock.withLock {
            if let error = failStartIpc { throw error }
            _calls.append("startIpc \(socketPath)")
            _ipcHandler = handler
        }
    }

    func stopIpc() { lock.withLock { _calls.append("stopIpc") } }

    func resume(id: UInt64) throws { lock.withLock { _calls.append("resume \(id)") } }
    func cancel(id: UInt64) throws { lock.withLock { _calls.append("cancel \(id)") } }

    func snapshot(id: UInt64) throws -> DownloadSnapshot {
        try lock.withLock {
            guard let snapshot = _snapshots[id] else { throw EngineError.UnknownDownload(message: "unknown \(id)") }
            return snapshot
        }
    }

    func snapshots() -> [DownloadSnapshot] {
        lock.withLock { _snapshots.values.sorted { $0.id < $1.id } }
    }

    /// Mengubah snapshot unduhan `id` seperti yang akan dilakukan engine nyata.
    func update(
        _ id: UInt64, state: DownloadState? = nil, downloaded: UInt64? = nil, total: UInt64?? = nil,
        speed: UInt64? = nil, segments: [SegmentSnapshot]? = nil, error: String?? = nil, dest: String? = nil
    ) {
        lock.withLock {
            guard var s = _snapshots[id] else { return }
            if let state { s.state = state }
            if let downloaded { s.downloadedBytes = downloaded }
            if let total { s.totalBytes = total }
            if let speed { s.speedBytesPerSec = speed }
            if let segments { s.segments = segments }
            if let error { s.errorMessage = error }
            if let dest { s.destPath = dest }
            _snapshots[id] = s
        }
    }
}

extension DownloadItem {
    /// Item siap pakai untuk tes yang tidak peduli pada URL atau nama berkas.
    static func fixture(
        id: UInt64 = 1, name: String = "file.bin", state: DownloadState = .downloading,
        downloaded: UInt64 = 0, total: UInt64? = nil, speed: UInt64 = 0
    ) -> DownloadItem {
        DownloadItem(
            sourceHost: "example.com",
            snapshot: DownloadSnapshot(
                id: id, destPath: "/tmp/\(name)", state: state, totalBytes: total, downloadedBytes: downloaded,
                speedBytesPerSec: speed, segments: [], errorMessage: nil))
    }
}
