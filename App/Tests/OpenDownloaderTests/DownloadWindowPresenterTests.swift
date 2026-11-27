import AppKit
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

    private final class RecordingWindow: NSWindow {
        var closed = 0
        override func close() { closed += 1 }
    }

    @Test("on completion the window is brought up only when asked, otherwise it is closed")
    func completion() async throws {
        let presenter = DownloadWindowPresenter()
        var opened: [UInt64?] = []
        presenter.openWindow = { opened.append($0.liveDownloadID) }

        let window = RecordingWindow()
        presenter.windowAppeared(window, for: 1)
        presenter.completed(1, show: false)
        try await settle()
        #expect(window.closed == 1 && opened.isEmpty)

        // Disembunyikan lebih dulu (tidak ada jendela terdaftar): tetap dibuka lagi kalau diminta.
        presenter.completed(2, show: true)
        presenter.completed(3, show: false)
        try await settle()
        #expect(opened == [2])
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
