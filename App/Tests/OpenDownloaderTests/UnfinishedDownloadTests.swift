import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

/// Unduhan yang belum selesai setelah aplikasi dibuka ulang, Mac yang tetap bangun, dan berkas yang dipindah.
@Suite("Unfinished downloads")
final class UnfinishedDownloadTests {
    private let folder: URL
    private var saved: URL { folder.appendingPathComponent("unfinished.json") }
    private var history: URL { folder.appendingPathComponent("history.json") }

    init() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("odl-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    deinit { try? FileManager.default.removeItem(at: folder) }

    private func open() -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        return (DownloadStore(engine: engine, downloadsFolder: folder, historyURL: history, unfinishedURL: saved), engine)
    }

    @Test("running, paused, and failed downloads come back without starting; finished and removed ones do not")
    func comesBack() throws {
        let (store, engine) = open()
        for name in ["run", "pause", "fail", "done", "gone"] { store.add(urlString: "https://x.com/\(name).zip") }
        engine.update(1, downloaded: 40, total: 100)
        engine.update(2, state: .paused, downloaded: 10, total: 90)
        engine.update(3, state: .failed, error: "boom")
        engine.update(4, state: .completed)
        store.cancel(5)
        store.setShowsCompletionWindow(false, for: 2)
        store.flushHistory()

        let (again, next) = open()
        #expect(next.calls == ["restore 1", "restore 2", "restore 3"])
        let live = again.items.filter { $0.snapshot.state != .completed }
        #expect(live.map(\.title) == ["run.zip", "pause.zip", "fail.zip"])
        #expect(live.map(\.snapshot.state) == [.paused, .paused, .failed])
        #expect(live.map(\.snapshot.downloadedBytes) == [40, 10, 0])
        #expect(live[2].snapshot.errorMessage == "boom")
        #expect(live[0].sourceURL?.absoluteString == "https://x.com/run.zip")
        #expect(again.showsCompletionWindow(1) && !again.showsCompletionWindow(2))
        #expect(again.count(for: .completed) == 1)
    }

    @Test("the list is on disk as soon as it changes, so a crash loses nothing")
    func savedImmediately() {
        let (store, engine) = open()
        store.add(urlString: "https://x.com/a.zip")
        #expect(open().0.items.map(\.title) == ["a.zip"])
        engine.update(1, state: .completed)
        store.refresh()
        #expect(open().1.calls.isEmpty)
    }

    @Test("the original request is kept, but never the browser session")
    func keepsRequestWithoutCookies() throws {
        let (store, _) = open()
        _ = try store.addFromHost(
            IpcAddRequest(
                url: "https://www.youtube.com/watch?v=abc", filename: "clip.mp4", referrer: "https://x.com/",
                cookies: "session=secret", userAgent: "UA", audioFormat: .mp3, maxHeight: 720))
        #expect(try !String(contentsOf: saved, encoding: .utf8).contains("secret"))
        let mode = try FileManager.default.attributesOfItem(atPath: saved.path)[.posixPermissions] as? Int
        #expect(mode == 0o600)

        let spec = try #require(open().1.specs.first)
        #expect(spec.headers == [HeaderField(name: "Referer", value: "https://x.com/"), HeaderField(name: "User-Agent", value: "UA")])
        #expect(spec.audioFormat == .mp3 && spec.maxHeight == 720)
        #expect(spec.destPath.hasSuffix("/clip.mp3"))
    }

    @Test("an old failure is not announced again, a new one is")
    func oldFailuresAreQuiet() {
        let (store, engine) = open()
        store.add(urlString: "https://x.com/a.zip")
        engine.update(1, state: .failed, error: "boom")
        store.refresh()

        let (again, next) = open()
        var failures = 0
        again.onFailed = { _ in failures += 1 }
        again.refresh()
        #expect(failures == 0)
        next.update(1, state: .downloading)
        again.refresh()
        next.update(1, state: .failed)
        again.refresh()
        #expect(failures == 1)
    }

    @Test("leftovers from last time do not hold back the finish action until they are resumed")
    func leftoversDoNotCount() {
        open().0.add(urlString: "https://x.com/a.zip")
        let (store, engine) = open()
        #expect(store.count(for: .paused) == 1 && store.pausedCount == 0)
        store.resume(1)
        #expect(engine.calls.last == "resume 1" && store.pausedCount == 1)
    }

    @Test("an unreadable file is reported and left alone")
    func unreadable() throws {
        try Data("not json".utf8).write(to: saved)
        let (store, _) = open()
        #expect(store.lastError?.contains("unfinished downloads") == true)
        store.add(urlString: "https://x.com/a.zip")
        #expect(try String(contentsOf: saved, encoding: .utf8) == "not json")
    }

    @Test("quitting pauses what is running so its data is written, without waiting forever")
    func suspendsOnQuit() {
        let (store, engine) = open()
        store.add(urlString: "https://x.com/a.zip")
        store.add(urlString: "https://x.com/b.zip")
        engine.update(2, state: .paused)
        engine.update(1, downloaded: 70)
        store.suspendForQuit(timeout: 0.05)
        #expect(engine.calls.filter { $0.hasPrefix("pause") } == ["pause 1"])
        #expect(open().0.items.map(\.snapshot.downloadedBytes) == [70, 0])
    }

    // MARK: Tetap bangun

    @Test("the Mac is kept awake once while downloading and released afterwards")
    func keepAwake() {
        var log: [String] = []
        let awake = KeepAwake(begin: { log.append("begin"); return NSObject() }, end: { _ in log.append("end") })
        for isDownloading in [false, true, true, false, false, true] { awake.update(isDownloading: isDownloading) }
        #expect(log == ["begin", "end", "begin"])
    }

    // MARK: Berkas dipindah

    @Test("a moved file is followed in this session and after reopening, also when it is moved again")
    func movedFile() {
        let (store, engine) = open()
        store.add(urlString: "https://x.com/a.zip")
        store.fileMoved(1, to: URL(fileURLWithPath: "/tmp/early.zip"))
        #expect(store.items.first?.title == "a.zip", "belum selesai")
        engine.update(1, state: .completed)
        store.refresh()
        store.fileMoved(1, to: URL(fileURLWithPath: "/tmp/Movies/a 2.zip"))
        store.refresh()
        #expect(store.item(1)?.destination.path == "/tmp/Movies/a 2.zip" && store.item(1)?.title == "a 2.zip")

        let again = open().0
        #expect(again.items.map(\.destination.path) == ["/tmp/Movies/a 2.zip"])
        again.fileMoved(again.items[0].id, to: URL(fileURLWithPath: "/tmp/b.zip"))
        #expect(open().0.items.map(\.destination.path) == ["/tmp/b.zip"])
    }

    @Test("the new location is found after a move, and a copy or a deletion is not mistaken for one")
    func tracksMoves() async throws {
        let file = folder.appendingPathComponent("a.bin")
        let target = folder.appendingPathComponent("sub/b.bin")
        try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("x".utf8).write(to: file)

        let copied = try #require(MovedFileTracker(file))
        #expect(await copied.newLocation(attempts: 2, every: .milliseconds(1)) == nil)
        let moved = try #require(MovedFileTracker(file))
        try FileManager.default.moveItem(at: file, to: target)
        let found = await moved.newLocation(attempts: 2, every: .milliseconds(1))
        #expect(found?.resolvingSymlinksInPath().path == target.resolvingSymlinksInPath().path)
        let deleted = try #require(MovedFileTracker(target))
        try FileManager.default.removeItem(at: target)
        #expect(await deleted.newLocation(attempts: 2, every: .milliseconds(1)) == nil)
        #expect(MovedFileTracker(file) == nil)
    }
}
