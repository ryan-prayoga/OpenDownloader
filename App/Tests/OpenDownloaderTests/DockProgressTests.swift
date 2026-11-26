import CoreBridge
import Testing

@testable import OpenDownloader

@Suite("DockProgress")
struct DockProgressTests {
    private func item(_ state: DownloadState, done: UInt64, total: UInt64?) -> DownloadItem {
        DownloadItem.fixture(state: state, downloaded: done, total: total)
    }

    @Test("averages bytes across active downloads that know their size")
    func fraction() {
        let items = [item(.downloading, done: 50, total: 100), item(.downloading, done: 100, total: 100)]
        #expect(DockProgress.fraction(items: items) == 0.75)
    }

    @Test("ignores finished, paused, and unknown-size items")
    func ignores() {
        let items = [
            item(.downloading, done: 25, total: 100), item(.paused, done: 90, total: 100),
            item(.completed, done: 100, total: 100), item(.downloading, done: 999, total: nil),
        ]
        #expect(DockProgress.fraction(items: items) == 0.25)
    }

    @Test("no active downloads means no progress bar")
    func none() {
        #expect(DockProgress.fraction(items: []) == nil)
        #expect(DockProgress.fraction(items: [item(.completed, done: 1, total: 1)]) == nil)
        #expect(DockProgress.fraction(items: [item(.downloading, done: 0, total: 0)]) == nil)
    }

    @Test("badge counts active downloads and is empty when idle")
    func badge() {
        #expect(DockProgress.badge(items: [item(.downloading, done: 0, total: 10), item(.downloading, done: 0, total: nil)]) == "2")
        #expect(DockProgress.badge(items: [item(.paused, done: 0, total: 10)]) == "")
        #expect(DockProgress.badge(items: []) == "")
    }
}
