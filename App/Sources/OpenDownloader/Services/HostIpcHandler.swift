import CoreBridge
import Dispatch

/// Menerima permintaan dari native host Chrome. Dipanggil Rust dari thread latar belakang
/// (bukan thread utama), jadi aman memakai `DispatchQueue.main.sync` untuk menyentuh store.
nonisolated final class HostIpcHandler: IpcAddHandler {
    private let store: DownloadStore

    init(store: DownloadStore) {
        self.store = store
    }

    func addDownload(request: IpcAddRequest) throws -> UInt64 {
        try DispatchQueue.main.sync {
            try MainActor.assumeIsolated { try store.addFromHost(request) }
        }
    }
}
