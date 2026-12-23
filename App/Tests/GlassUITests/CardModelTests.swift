import Foundation
import Testing

@testable import GlassUI

@Suite("DownloadCardModel")
struct CardModelTests {
    private let en = Locale(identifier: "en_US")

    private func model(
        _ status: DownloadStatus, total: UInt64? = 4_600_000_000, done: UInt64 = 3_400_000_000,
        speed: UInt64 = 38_400_000, error: String? = nil
    ) -> DownloadCardModel {
        DownloadCardModel(
            id: 1, title: "a.dmg", status: status, totalBytes: total, downloadedBytes: done,
            speedBytesPerSecond: speed, errorMessage: error)
    }

    @Test("downloading shows progress and time remaining")
    func downloading() {
        // 1.2 GB tersisa pada 38.4 MB/s = 31.25 detik, dibulatkan ke atas.
        #expect(model(.downloading).detail(locale: en) == "3.4 GB of 4.6 GB • 32 sec left")
    }

    @Test("downloading without speed omits the estimate")
    func stalled() {
        #expect(model(.downloading, speed: 0).detail(locale: en) == "3.4 GB of 4.6 GB")
    }

    @Test("downloading with unknown total shows only the received bytes")
    func unknownTotal() {
        #expect(model(.downloading, total: nil, done: 1_500_000).detail(locale: en) == "1.5 MB")
    }

    @Test("paused is labelled")
    func paused() {
        #expect(model(.paused, speed: 0).detail(locale: en) == "3.4 GB of 4.6 GB • Paused")
    }

    @Test("completed shows the final size")
    func completed() {
        #expect(model(.completed, done: 4_600_000_000, speed: 0).detail(locale: en) == "4.6 GB • Completed")
    }

    @Test("failed prefers the error message")
    func failed() {
        #expect(model(.failed, error: "The server responded with HTTP 404").detail(locale: en) == "The server responded with HTTP 404")
        #expect(model(.failed).detail(locale: en) == "Failed")
    }

    @Test("cancelled is labelled")
    func cancelled() {
        #expect(model(.cancelled).detail(locale: en) == "Cancelled")
    }

    @Test("the time remaining stands on its own, only while there is an estimate")
    func timeRemaining() {
        #expect(model(.downloading).timeRemaining == "32 sec left")
        #expect(model(.downloading, speed: 0).timeRemaining == nil)
        #expect(model(.downloading, total: nil).timeRemaining == nil)
        #expect(model(.paused).timeRemaining == nil)
    }

    @Test("the size text has no status words, and shows only the total once completed")
    func sizeText() {
        #expect(model(.paused).sizeText(locale: en) == "3.4 GB of 4.6 GB")
        #expect(model(.downloading, total: nil, done: 1_500_000).sizeText(locale: en) == "1.5 MB")
        #expect(model(.completed, done: 4_600_000_000).sizeText(locale: en) == "4.6 GB")
        #expect(model(.completed, total: nil, done: 1_500_000).sizeText(locale: en) == "1.5 MB")
    }

    @Test("stages without measurable progress are named instead of showing a stuck number")
    func phases() {
        func card(_ title: String, _ phase: DownloadPhase?, _ status: DownloadStatus = .downloading) -> DownloadCardModel {
            DownloadCardModel(
                id: 1, title: title, status: status, phase: phase, totalBytes: 5_100_000,
                downloadedBytes: 5_100_000, speedBytesPerSecond: 263_000)
        }
        #expect(card("a.mp3", .preparing).detail(locale: en) == "Preparing…")
        #expect(card("a.mp3", .processing).detail(locale: en) == "Converting to MP3…")
        #expect(card("a.mp4", .processing).activity == "Finishing…")
        #expect(card("a.mp3", .processing).fraction == nil)
        #expect(card("a.mp3", .processing).timeRemaining == nil)
        #expect(card("a.mp3", .transferringSource).sizeText(locale: en) == "5.1 MB of 5.1 MB source audio")
        #expect(card("a.mp3", .processing, .completed).activity == nil)
    }

    @Test("fraction follows downloaded and total")
    func fraction() {
        #expect(model(.downloading, total: 200, done: 50).fraction == 0.25)
        #expect(model(.downloading, total: nil).fraction == nil)
    }
}
