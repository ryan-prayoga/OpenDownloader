import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

/// Klik notifikasi "Download failed" harus sampai ke unduhan yang gagal itu.
@Suite("Failure notifications")
final class NotificationTests {
    private let folder: URL
    private var saved: URL { folder.appendingPathComponent("unfinished.json") }

    init() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("odl-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    deinit { try? FileManager.default.removeItem(at: folder) }

    private func open() -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        return (DownloadStore(engine: engine, downloadsFolder: folder, unfinishedURL: saved), engine)
    }

    /// Dua unduhan, yang kedua gagal; kembalikan apa yang dibawa notifikasinya.
    private func failSecond(_ store: DownloadStore, _ engine: FakeEngine) throws -> FailureNotice {
        var notice: FailureNotice?
        store.onFailed = { notice = NotificationService.failureNotice(in: NotificationService.failedContent(for: $0).userInfo) }
        store.add(urlString: "https://x.com/ok.zip")
        store.add(urlString: "https://x.com/broken.zip")
        engine.update(2, state: .failed, error: .some("boom"))
        store.refresh()
        return try #require(notice)
    }

    @Test("the notification leads back to the download that failed")
    func opensFailedDownload() throws {
        let (store, engine) = open()
        let notice = try failSecond(store, engine)
        #expect(store.downloadID(for: notice) == 2)
    }

    @Test("after a relaunch, when ids have changed, it still finds the same file")
    func survivesRelaunch() throws {
        let (store, engine) = open()
        var notice = try failSecond(store, engine)
        store.cancel(1)
        store.flushHistory()
        notice.session = UUID().uuidString  // notifikasi dari sesi sebelumnya

        let (again, _) = open()
        #expect(again.items.map(\.title) == ["broken.zip"])
        #expect(again.downloadID(for: notice) == again.items.first?.id)
        #expect(again.items.first?.id != notice.id)
    }

    @Test("a removed download opens nothing, and other notifications are not failure notices")
    func nothingToOpen() throws {
        let (store, engine) = open()
        let notice = try failSecond(store, engine)
        store.cancel(2)
        #expect(store.downloadID(for: notice) == nil)
        #expect(NotificationService.failureNotice(in: ["path": "/tmp/done.zip"]) == nil)
    }
}
