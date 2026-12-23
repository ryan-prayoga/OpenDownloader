import CoreBridge
import Foundation
import GlassUI
import Testing

@testable import OpenDownloader

@Suite("DownloadStore")
struct DownloadStoreTests {
    private let folder = URL(fileURLWithPath: "/tmp/dl")

    private func makeStore(exists: @escaping (URL) -> Bool = { _ in false }) -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        return (DownloadStore(engine: engine, downloadsFolder: folder, fileExists: exists), engine)
    }

    // MARK: menambah unduhan

    @Test("add plans the destination from the URL and passes a clean spec to the engine")
    func addBuildsSpec() {
        let (store, engine) = makeStore()
        #expect(store.add(urlString: "https://x.com/files/report%20v2.pdf?sig=1"))
        #expect(engine.specs.count == 1)
        #expect(engine.specs[0].url == "https://x.com/files/report%20v2.pdf?sig=1")
        #expect(engine.specs[0].destPath == "/tmp/dl/report v2.pdf")
        #expect(engine.specs[0].headers.isEmpty)
        #expect(engine.specs[0].expectedSha256 == nil)
        #expect(store.items.map(\.title) == ["report v2.pdf"])
    }

    @Test("multiple selected videos use their media URLs and other pasted links are still accepted")
    func addSelectedVideos() throws {
        let (store, engine) = makeStore()
        let page = try #require(URL(string: "https://example.com/demo/"))
        let tokyo = try #require(URL(string: "https://example.com/tokyo.mp4"))
        let bird = try #require(URL(string: "https://media.example.com/bird-video.mp4"))
        let choices = [
            WebVideoChoice(url: tokyo, userAgent: "Main WebKit"),
            WebVideoChoice(url: bird, userAgent: "Frame WebKit"),
        ]

        #expect(store.addLinks(
            from: "\(page.absoluteString)\nhttps://example.com/report.pdf", selectedVideos: [page: choices]) == 3)
        #expect(engine.specs.map(\.url) == [tokyo.absoluteString, bird.absoluteString, "https://example.com/report.pdf"])
        #expect(engine.specs.map(\.destPath) == ["/tmp/dl/tokyo.mp4", "/tmp/dl/bird-video.mp4", "/tmp/dl/report.pdf"])
        #expect(engine.specs.map(\.headers) == [
            [HeaderField(name: "User-Agent", value: "Main WebKit")],
            [HeaderField(name: "User-Agent", value: "Frame WebKit")],
            [],
        ])
    }

    @Test("the video quality cap is passed to the engine and can change between downloads")
    func videoHeight() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        store.maxVideoHeight = 720
        store.add(urlString: "https://x.com/b.bin")
        store.maxVideoHeight = nil
        store.add(urlString: "https://x.com/c.bin")
        #expect(engine.specs.map(\.maxHeight) == [nil, 720, nil])
    }

    @Test("audio format is passed for video pages and sets the extension, but is ignored for plain files")
    func audioOnly() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://www.youtube.com/watch?v=jNQXAC9IVRw", audio: .m4a)
        store.add(urlString: "https://x.com/report.pdf", audio: .mp3)
        store.add(urlString: "https://www.youtube.com/watch?v=abc")
        store.add(urlString: "https://vimeo.com/76979871", audio: .mp3)
        #expect(engine.specs.map(\.audioFormat) == [.m4a, nil, nil, .mp3])
        #expect(engine.specs.map { URL(fileURLWithPath: $0.destPath).lastPathComponent }
            == ["youtube-jNQXAC9IVRw.m4a", "report.pdf", "youtube-abc.mp4", "vimeo-76979871.mp3"])
    }

    @Test("a host request with an audio format keeps it and swaps the suggested extension")
    func hostAudioOnly() throws {
        let (store, engine) = makeStore()
        _ = try store.addFromHost(
            IpcAddRequest(
                url: "https://www.youtube.com/watch?v=jNQXAC9IVRw", filename: "Me at the zoo.mp4", referrer: nil,
                cookies: nil, userAgent: nil, audioFormat: .mp3))
        #expect(engine.specs[0].audioFormat == .mp3)
        #expect(URL(fileURLWithPath: engine.specs[0].destPath).lastPathComponent == "Me at the zoo.mp3")
    }

    @Test("a quality picked in the extension overrides the setting; without one the setting applies")
    func hostQuality() throws {
        let (store, engine) = makeStore()
        store.maxVideoHeight = 720
        let page = "https://www.youtube.com/watch?v=jNQXAC9IVRw"
        _ = try store.addFromHost(
            IpcAddRequest(url: page, filename: nil, referrer: nil, cookies: nil, userAgent: nil, maxHeight: 2160))
        _ = try store.addFromHost(
            IpcAddRequest(url: page, filename: nil, referrer: nil, cookies: nil, userAgent: nil))
        #expect(engine.specs.map(\.maxHeight) == [2160, 720])
    }

    @Test("every started download asks for the window, from the UI or the browser; rejected ones do not")
    func startedHook() throws {
        let (store, _) = makeStore()
        var startedIDs: [UInt64] = []
        store.onStarted = { startedIDs.append($0) }
        store.add(urlString: "https://x.com/a.bin")
        _ = try store.addFromHost(
            IpcAddRequest(url: "https://x.com/b.bin", filename: nil, referrer: nil, cookies: nil, userAgent: nil))
        // ID yang dikirim sudah bisa dicari: jendela unduhan membukanya langsung.
        #expect(startedIDs.count == 2 && Set(startedIDs).count == 2)
        #expect(startedIDs.map { store.item($0)?.id } == startedIDs.map { Optional($0) })
        store.add(urlString: "not a link")
        #expect(throws: EngineError.self) {
            try store.addFromHost(
                IpcAddRequest(url: "javascript:alert(1)", filename: nil, referrer: nil, cookies: nil, userAgent: nil))
        }
        #expect(startedIDs.count == 2)
        // Dibatalkan = hilang dari store, jadi jendelanya menutup.
        store.cancel(startedIDs[0])
        #expect(store.item(startedIDs[0]) == nil && store.item(startedIDs[1]) != nil)
    }

    @Test("surrounding whitespace is ignored")
    func trims() {
        let (store, engine) = makeStore()
        #expect(store.add(urlString: "  \nhttps://x.com/a.zip\t "))
        #expect(engine.specs.first?.url == "https://x.com/a.zip")
    }

    @Test("non-http URLs are rejected before reaching the engine")
    func rejects() {
        let (store, engine) = makeStore()
        #expect(!store.add(urlString: "javascript:alert(1)"))
        #expect(!store.add(urlString: "not a url"))
        #expect(store.lastError != nil)
        #expect(engine.specs.isEmpty)
        #expect(store.items.isEmpty)
    }

    @Test("addLinks adds every link found in pasted text")
    func addLinks() {
        let (store, engine) = makeStore()
        #expect(store.addLinks(from: "https://a.com/1.zip\nhttps://b.com/2.zip") == 2)
        #expect(engine.specs.map(\.url) == ["https://a.com/1.zip", "https://b.com/2.zip"])
    }

    @Test("addLinks reports an error when the text has no links")
    func addLinksNone() {
        let (store, engine) = makeStore()
        #expect(store.addLinks(from: "hello world") == 0)
        #expect(store.lastError != nil)
        #expect(engine.specs.isEmpty)
    }

    @Test("the same file added twice gets a distinct destination")
    func duplicates() {
        let (store, engine) = makeStore()
        #expect(store.add(urlString: "https://x.com/a.bin"))
        #expect(store.add(urlString: "https://x.com/a.bin"))
        #expect(engine.specs.map(\.destPath) == ["/tmp/dl/a.bin", "/tmp/dl/a (1).bin"])
    }

    @Test("files already on disk also count as taken")
    func existingOnDisk() {
        let (store, engine) = makeStore(exists: { $0.path == "/tmp/dl/a.bin" })
        #expect(store.add(urlString: "https://x.com/a.bin"))
        #expect(engine.specs.first?.destPath == "/tmp/dl/a (1).bin")
    }

    @Test("engine errors become a readable message")
    func engineError() {
        let (store, engine) = makeStore()
        engine.failNextAdd = EngineError.InvalidRequest(message: "bad request")
        #expect(!store.add(urlString: "https://x.com/a.bin"))
        #expect(store.lastError == "bad request")
        #expect(store.items.isEmpty)
    }

    // MARK: sinkronisasi dengan engine

    @Test("refresh mirrors the engine snapshot")
    func refreshMirrors() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        engine.update(1, downloaded: 50, total: .some(100), speed: 10)
        store.refresh()
        #expect(store.items[0].snapshot.downloadedBytes == 50)
        #expect(store.items[0].snapshot.totalBytes == 100)
        #expect(store.items[0].snapshot.speedBytesPerSec == 10)
    }

    @Test("completion fires exactly once")
    func completionOnce() {
        let (store, engine) = makeStore()
        var completed: [String] = []
        store.onCompleted = { completed.append($0.title) }
        store.add(urlString: "https://x.com/a.bin")
        engine.update(1, state: .completed, downloaded: 100, total: .some(100))
        store.refresh()
        store.refresh()
        #expect(completed == ["a.bin"])
    }

    @Test("completed downloads are restored with their final path without replaying completion events")
    func restoresCompletionHistory() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let history = directory.appendingPathComponent("history.json")
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: directory, historyURL: history)
        store.add(urlString: "https://videos.example/original.mp4?token=private")
        store.add(urlString: "https://videos.example/incomplete.mp4")
        let finalPath = directory.appendingPathComponent("final.ts").path
        engine.update(1, state: .completed, downloaded: 42, total: .some(42), dest: finalPath)

        var notified = false
        store.onCompleted = { _ in notified = true }
        store.flushHistory()
        #expect(!notified)
        #expect(!(try String(contentsOf: history, encoding: .utf8)).contains("token="))

        let nextEngine = FakeEngine()
        let reopened = DownloadStore(engine: nextEngine, downloadsFolder: directory, historyURL: history)
        reopened.onCompleted = { _ in notified = true }
        reopened.add(urlString: "https://videos.example/new.mp4")
        let restored = try #require(reopened.items.first)
        #expect(reopened.items.map(\.title) == ["final.ts", "new.mp4"])
        #expect(restored.id != reopened.items.last?.id)
        #expect(restored.destination.path == finalPath && restored.sourceHost == "videos.example")
        #expect(restored.snapshot.state == .completed && restored.snapshot.downloadedBytes == 42)
        #expect(!notified)
    }

    @Test("clearing a restored download stays cleared across restarts and keeps the file")
    func clearsRestoredHistory() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let history = directory.appendingPathComponent("history.json")
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: directory, historyURL: history)
        store.add(urlString: "https://example.com/finished.bin")
        let file = try #require(store.items.first?.destination)
        try Data([1, 2, 3]).write(to: file)
        engine.update(1, state: .completed, downloaded: 3, total: .some(3))
        store.refresh()

        let nextEngine = FakeEngine()
        let reopened = DownloadStore(engine: nextEngine, downloadsFolder: directory, historyURL: history)
        let request = try #require(reopened.deletionRequestForVisible())
        reopened.delete(request, trashFiles: false)
        let again = DownloadStore(engine: FakeEngine(), downloadsFolder: directory, historyURL: history)
        #expect(again.items.isEmpty && nextEngine.calls.isEmpty)
        #expect(try Data(contentsOf: file) == Data([1, 2, 3]))
    }

    @Test("failures do not look like completions")
    func failureIsNotCompletion() {
        let (store, engine) = makeStore()
        var fired = false
        store.onCompleted = { _ in fired = true }
        store.add(urlString: "https://x.com/a.bin")
        engine.update(1, state: .failed, error: .some("boom"))
        store.refresh()
        #expect(!fired)
        #expect(store.items[0].snapshot.errorMessage == "boom")
    }

    @Test("failure is reported once, and again only after a new failure")
    func failureNotifiesOnce() {
        let (store, engine) = makeStore()
        var failed: [String?] = []
        store.onFailed = { failed.append($0.snapshot.errorMessage) }
        store.add(urlString: "https://x.com/a.bin")
        engine.update(1, state: .failed, error: .some("boom"))
        store.refresh()
        store.refresh()
        #expect(failed == ["boom"])
        engine.update(1, state: .downloading)
        store.refresh()
        engine.update(1, state: .failed, error: .some("again"))
        store.refresh()
        #expect(failed == ["boom", "again"])
    }

    @Test("active count and total speed only include downloading items")
    func totals() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        store.add(urlString: "https://x.com/b.bin")
        engine.update(1, speed: 30)
        engine.update(2, state: .paused, speed: 99)
        store.refresh()
        #expect(store.activeCount == 1)
        #expect(store.totalSpeed == 30)
    }

    // MARK: kontrol

    @Test("pauseAll pauses only running downloads, resumeAll resumes only paused ones")
    func bulk() {
        let (store, engine) = makeStore()
        for name in ["a", "b", "c"] { store.add(urlString: "https://x.com/\(name).bin") }
        engine.update(2, state: .paused)
        engine.update(3, state: .completed)
        store.refresh()

        store.pauseAll()
        #expect(engine.calls.filter { $0.hasPrefix("pause") } == ["pause 1"])
        store.resumeAll()
        #expect(engine.calls.filter { $0.hasPrefix("resume") } == ["resume 2"])
    }

    @Test("cancel calls the engine and hides the item")
    func cancel() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        store.cancel(1)
        #expect(engine.calls.contains("cancel 1"))
        engine.update(1, state: .cancelled)
        store.refresh()
        #expect(store.items.isEmpty)
    }

    @Test("control errors are surfaced")
    func controlError() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        engine.failPause = EngineError.InvalidState(message: "cannot pause now")
        store.pause(1)
        #expect(store.lastError == "cannot pause now")
    }

    // MARK: jendela saat selesai

    @Test("showing the window on completion follows the setting until a download is changed on its own")
    func completionWindowChoice() {
        let (store, _) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        store.add(urlString: "https://x.com/b.bin")
        #expect(store.showsCompletionWindow(1) && store.showsCompletionWindow(2))

        store.setShowsCompletionWindow(false, for: 1)
        #expect(!store.showsCompletionWindow(1) && store.showsCompletionWindow(2))

        store.showCompletionWindowByDefault = false
        #expect(!store.showsCompletionWindow(2))
        store.setShowsCompletionWindow(true, for: 1)
        #expect(store.showsCompletionWindow(1))
    }

    @Test("the setting is on unless the user turned it off")
    func completionWindowSetting() {
        let defaults = UserDefaults(suiteName: "odl-complete-\(UUID().uuidString)")!
        #expect(AppSettings(defaults: defaults).showCompletionWindow)
        defaults.set(false, forKey: AppSettings.showCompletionWindowKey)
        #expect(!AppSettings(defaults: defaults).showCompletionWindow)
    }

    // MARK: hapus

    /// 1 = selesai, 2 = dijeda, 3 = sedang mengunduh.
    private func storeForDeletion(trash: @escaping (URL) throws -> Void) -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: folder, fileExists: { _ in false }, trashFile: trash)
        for name in ["done.bin", "paused.bin", "active.bin"] { store.add(urlString: "https://x.com/\(name)") }
        engine.update(1, state: .completed)
        engine.update(2, state: .paused)
        store.refresh()
        return (store, engine)
    }

    @Test("asking to delete only describes what would happen; nothing changes until confirmed")
    func deletionRequestIsInert() throws {
        var trashed: [URL] = []
        let (store, engine) = storeForDeletion { trashed.append($0) }
        let request = try #require(store.deletionRequest(downloads: [1, 2, 3, 99]))
        #expect(request.downloadIDs == [1, 2, 3])
        #expect((request.completed, request.unfinished, request.count) == (1, 2, 3))
        #expect(request.title == "Remove 3 downloads from the list?")
        #expect(store.items.count == 3 && trashed.isEmpty && !engine.calls.contains { $0.hasPrefix("cancel") })
        #expect(store.deletionRequest(downloads: [99]) == nil)
        #expect(store.deletionRequest(downloads: [1])?.title == "Remove “done.bin” from the list?")
    }

    @Test("hiding completed from the menu leaves the main list, files and unfinished downloads alone")
    func hideCompletedFromMenu() {
        var trashed: [URL] = []
        let (store, engine) = storeForDeletion { trashed.append($0) }
        engine.update(3, state: .completed)
        store.refresh()
        store.hideCompletedFromMenu()
        #expect(store.menuHidden == [1, 3])
        #expect(store.items.map(\.id) == [1, 2, 3])
        #expect(trashed.isEmpty && !engine.calls.contains { $0.hasPrefix("cancel") })
    }

    @Test("hiding one item from the menu ignores unfinished downloads")
    func hideOneFromMenu() {
        let (store, _) = storeForDeletion { _ in }
        store.hideFromMenu(2)
        #expect(store.menuHidden.isEmpty)
        store.hideFromMenu(1)
        #expect(store.menuHidden == [1] && store.items.count == 3)
    }

    @Test("a download hidden from the menu stays hidden across restarts but remains in the list")
    func hiddenFromMenuPersists() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let history = directory.appendingPathComponent("history.json")
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: directory, historyURL: history)
        store.add(urlString: "https://example.com/a.bin")
        store.add(urlString: "https://example.com/b.bin")
        engine.update(1, state: .completed)
        engine.update(2, state: .completed)
        store.refresh()
        store.hideFromMenu(1)

        let reopened = DownloadStore(engine: FakeEngine(), downloadsFolder: directory, historyURL: history)
        #expect(reopened.items.count == 2)
        let hidden = reopened.items.filter { reopened.menuHidden.contains($0.id) }
        #expect(hidden.map(\.title) == ["a.bin"])
    }

    @Test("deleting without files keeps every finished file and cancels only unfinished downloads")
    func deleteKeepingFiles() throws {
        var trashed: [URL] = []
        let (store, engine) = storeForDeletion { trashed.append($0) }
        store.select(1)
        store.delete(try #require(store.deletionRequest(downloads: [1, 2, 3])), trashFiles: false)
        #expect(store.items.isEmpty && trashed.isEmpty && store.selectedIDs.isEmpty)
        // Engine menolak membatalkan unduhan selesai.
        #expect(engine.calls.filter { $0.hasPrefix("cancel") } == ["cancel 2", "cancel 3"])
        #expect(store.lastError == nil)
        store.refresh()
        #expect(store.items.isEmpty)
    }

    @Test("deleting with files moves only finished files to the Trash")
    func deleteWithFiles() throws {
        var trashed: [URL] = []
        let (store, _) = storeForDeletion { trashed.append($0) }
        store.delete(try #require(store.deletionRequest(downloads: [1, 2, 3])), trashFiles: true)
        #expect(trashed.map(\.path) == ["/tmp/dl/done.bin"])
        #expect(store.items.isEmpty)
    }

    @Test("a file that cannot be trashed stays in the list with an error; the rest are deleted")
    func trashFailure() throws {
        let (store, _) = storeForDeletion { _ in throw CocoaError(.fileWriteNoPermission) }
        store.delete(try #require(store.deletionRequest(downloads: [1, 2])), trashFiles: true)
        #expect(store.items.map(\.id) == [1, 3])
        #expect(store.lastError?.contains("done.bin") == true)
    }

    @Test("a download that finishes while the dialog is open is removed, not cancelled, and its file kept")
    func finishedDuringConfirmation() throws {
        var trashed: [URL] = []
        let (store, engine) = storeForDeletion { trashed.append($0) }
        let request = try #require(store.deletionRequest(downloads: [3]))
        engine.update(3, state: .completed)
        store.delete(request, trashFiles: false)
        #expect(store.items.map(\.id) == [1, 2])
        #expect(!engine.calls.contains("cancel 3") && trashed.isEmpty && store.lastError == nil)
    }

    @Test("delete all covers what the sidebar shows; scheduled links only in All Downloads")
    func deleteAllFollowsTheView() throws {
        let (store, _) = storeForDeletion { _ in }
        store.schedule(text: "https://x.com/later.bin", at: Date().addingTimeInterval(3600))
        let all = try #require(store.deletionRequestForVisible())
        #expect(all.downloadIDs == [1, 2, 3] && all.scheduledIDs == store.scheduled.map(\.id) && all.count == 4)
        store.selection = .paused
        let paused = try #require(store.deletionRequestForVisible())
        #expect(paused.downloadIDs == [2] && paused.scheduledIDs.isEmpty)
        store.selection = .failed
        #expect(store.deletionRequestForVisible() == nil)
        store.selection = .all
        store.delete(all, trashFiles: false)
        #expect(store.items.isEmpty && store.scheduled.isEmpty)
    }

    @Test("the Trash action never touches folders and ignores files that are already gone")
    func trashGuards() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try DownloadStore.moveToTrash(directory.appendingPathComponent("missing.bin"))
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        #expect(throws: (any Error).self) { try DownloadStore.moveToTrash(directory) }
        #expect(FileManager.default.fileExists(atPath: directory.path))
    }

    // MARK: sidebar

    @Test("sidebar selection filters the list")
    func filtering() {
        let (store, engine) = makeStore()
        for name in ["a.mp4", "b.zip", "c.pdf", "d.mp3", "e.bin"] { store.add(urlString: "https://x.com/\(name)") }
        engine.update(2, state: .paused)
        engine.update(3, state: .completed)
        engine.update(4, state: .failed)
        store.refresh()

        func titles(_ selection: SidebarSelection) -> [String] {
            store.selection = selection
            return store.visibleItems.map(\.title)
        }
        #expect(titles(.all) == ["a.mp4", "b.zip", "c.pdf", "d.mp3", "e.bin"])
        #expect(titles(.downloading) == ["a.mp4", "e.bin"])
        #expect(titles(.paused) == ["b.zip"])
        #expect(titles(.completed) == ["c.pdf"])
        #expect(titles(.failed) == ["d.mp3"])
        #expect(titles(.category(.video)) == ["a.mp4"])
        #expect(titles(.category(.other)) == ["e.bin"])
    }

    @Test("sidebar counts per selection")
    func counts() {
        let (store, engine) = makeStore()
        for name in ["a.mp4", "b.zip"] { store.add(urlString: "https://x.com/\(name)") }
        engine.update(2, state: .completed)
        store.refresh()
        #expect(store.count(for: .all) == 2)
        #expect(store.count(for: .downloading) == 1)
        #expect(store.count(for: .completed) == 1)
        #expect(store.count(for: .category(.video)) == 1)
        #expect(store.count(for: .category(.audio)) == 0)
    }

    @Test("onRefresh reports the visible items after every refresh")
    func onRefresh() {
        let (store, engine) = makeStore()
        var seen: [[UInt64]] = []
        store.onRefresh = { seen.append($0.map(\.id)) }
        store.add(urlString: "https://x.com/a.bin")
        store.add(urlString: "https://x.com/b.bin")
        engine.update(1, state: .completed)
        store.refresh()
        store.delete(store.deletionRequest(downloads: [1])!, trashFiles: false)
        #expect(seen.last == [2])
        #expect(seen.count >= 3)
    }

    // MARK: permintaan dari native host

    private func hostRequest(
        url: String = "https://x.com/files/a.zip", filename: String? = nil, referrer: String? = nil,
        cookies: String? = nil, userAgent: String? = nil
    ) -> IpcAddRequest {
        IpcAddRequest(url: url, filename: filename, referrer: referrer, cookies: cookies, userAgent: userAgent)
    }

    @Test("a host request becomes a download with cookie, referer and user agent as headers")
    func hostRequestHeaders() throws {
        let (store, engine) = makeStore()
        let id = try store.addFromHost(hostRequest(referrer: "https://x.com/page", cookies: "session=abc", userAgent: "Mozilla/5.0"))
        #expect(id == 1)
        let headers = engine.specs[0].headers.map { "\($0.name): \($0.value)" }
        #expect(headers == ["Cookie: session=abc", "Referer: https://x.com/page", "User-Agent: Mozilla/5.0"])
        #expect(store.items.map(\.title) == ["a.zip"])
    }

    @Test("empty optional fields add no headers")
    func hostRequestWithoutExtras() throws {
        let (store, engine) = makeStore()
        _ = try store.addFromHost(hostRequest(referrer: "", cookies: nil, userAgent: ""))
        #expect(engine.specs[0].headers.isEmpty)
    }

    @Test("the filename suggested by the browser wins over the URL, after sanitizing")
    func hostRequestFilename() throws {
        let (store, engine) = makeStore()
        _ = try store.addFromHost(hostRequest(url: "https://x.com/download?id=9", filename: "Report Q3.pdf"))
        _ = try store.addFromHost(hostRequest(url: "https://x.com/d2", filename: "../../etc/passwd"))
        #expect(engine.specs[0].destPath == "/tmp/dl/Report Q3.pdf")
        let second = URL(fileURLWithPath: engine.specs[1].destPath)
        #expect(second.deletingLastPathComponent().path == "/tmp/dl", "nama dari browser tidak boleh keluar dari folder unduhan")
    }

    @Test("a host request with an invalid URL is rejected with a reason")
    func hostRequestInvalid() {
        let (store, engine) = makeStore()
        #expect(throws: EngineError.self) { try store.addFromHost(hostRequest(url: "javascript:alert(1)")) }
        #expect(engine.specs.isEmpty)
    }

    @Test("engine errors reach the host with their message")
    func hostRequestEngineError() {
        let (store, engine) = makeStore()
        engine.failNextAdd = EngineError.InvalidRequest(message: "header tidak valid")
        do {
            _ = try store.addFromHost(hostRequest())
            Issue.record("seharusnya melempar")
        } catch let error as EngineError {
            #expect(String(describing: error).contains("header tidak valid"))
        } catch {
            Issue.record("error salah: \(error)")
        }
    }

    @Test("the title follows the final path chosen by the engine (TS without ffmpeg becomes .ts)")
    func titleFollowsFinalPath() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/v/stream.m3u8")
        #expect(store.items.map(\.title) == ["stream.mp4"])
        engine.update(1, state: .completed, dest: "/tmp/dl/stream.ts")
        store.refresh()
        #expect(store.items.map(\.title) == ["stream.ts"])
        #expect(store.items[0].destination.path == "/tmp/dl/stream.ts")
    }

    // MARK: pemetaan ke kartu

    @Test("card model carries state and bytes")
    func cardModel() {
        let (store, engine) = makeStore()
        store.add(urlString: "https://x.com/a.bin")
        engine.update(
            1, state: .paused, downloaded: 30, total: .some(100), speed: 0)
        store.refresh()
        let card = store.items[0].cardModel
        #expect(card.id == 1)
        #expect(card.title == "a.bin")
        #expect(card.host == "x.com")
        #expect(card.status == .paused)
        #expect(card.totalBytes == 100)
        #expect(card.downloadedBytes == 30)
    }
}
