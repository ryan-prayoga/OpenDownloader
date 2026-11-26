import Foundation
import Testing

@testable import OpenDownloader

@Suite("DownloadWindowPresenter")
struct DownloadWindowPresenterTests {
    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(100))
    }

    @Test("a download that starts before the UI is ready still gets its window, exactly once")
    func queuedUntilReady() async throws {
        let presenter = DownloadWindowPresenter()
        var opened: [UInt64?] = []
        presenter.present(7)
        presenter.present(8)
        try await settle()
        presenter.openWindow = { opened.append($0.liveDownloadID) }
        try await settle()
        #expect(opened == [7, 8])
        // Jendela utama tampil lagi dan mengisi ulang: tidak membuka ulang yang lama.
        presenter.openWindow = { opened.append($0.liveDownloadID) }
        presenter.present(9)
        try await settle()
        #expect(opened == [7, 8, 9])
    }

    @Test("a window restored from an earlier launch points at no download, although IDs are reused")
    func staleSession() throws {
        let current = DownloadWindowRef(downloadID: 1)
        let restored = try JSONDecoder().decode(DownloadWindowRef.self, from: JSONEncoder().encode(current))
        #expect(restored == current && restored.liveDownloadID == 1)
        let earlier = DownloadWindowRef(session: UUID(), downloadID: 1)
        #expect(earlier.liveDownloadID == nil)
        #expect(earlier != current)
    }
}
