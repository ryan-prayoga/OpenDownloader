import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

/// Perbaikan dari QC UI/UX: peringatan Quit, jadwal, pencarian, urutan, dan tombol panah.
@Suite("Usability")
struct UsabilityTests {
    private func makeStore(_ names: [String] = [], defaults: UserDefaults? = nil) -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        let store = DownloadStore(
            engine: engine, downloadsFolder: URL(fileURLWithPath: "/tmp/dl"), fileExists: { _ in false },
            scheduleDefaults: defaults)
        for name in names { store.add(urlString: "https://x.com/\(name)") }
        return (store, engine)
    }

    // MARK: Quit

    private func snapshot(_ state: DownloadState, resumable: Bool? = true) -> DownloadSnapshot {
        DownloadSnapshot(
            id: 1, destPath: "/tmp/a", state: state, totalBytes: nil, downloadedBytes: 0, speedBytesPerSec: 0,
            segments: [], errorMessage: nil, resumable: resumable)
    }

    @Test("quitting asks only while something is downloading, and says what starts over")
    func quitPrompt() throws {
        #expect(QuitPrompt(snapshots: [], isAutomatic: false) == nil)
        #expect(QuitPrompt(snapshots: [snapshot(.completed), snapshot(.paused), snapshot(.failed)], isAutomatic: false) == nil)
        let one = try #require(QuitPrompt(snapshots: [snapshot(.downloading), snapshot(.paused)], isAutomatic: false))
        #expect(one.title == "Quit with 1 download in progress?" && !one.message.contains("start over"))
        let restarting = snapshot(.downloading, resumable: false)
        #expect(QuitPrompt(snapshots: [restarting], isAutomatic: false)?.message.contains("It will start over") == true)
        let mixed = try #require(QuitPrompt(snapshots: [snapshot(.downloading), restarting], isAutomatic: false))
        #expect(mixed.title == "Quit with 2 downloads in progress?" && mixed.message.contains("1 of them will start over"))
    }

    @Test("an automatic quit or a shutdown is never held up, because downloads are kept")
    func automaticQuit() {
        #expect(QuitPrompt(snapshots: [snapshot(.downloading)], isAutomatic: true) == nil)
    }

    // MARK: Jadwal

    @Test("the default start time is an hour from opening the sheet, not from launch")
    func scheduleDate() {
        let ui = UIState()
        let later = Date().addingTimeInterval(50_000)
        ui.refreshScheduleDate(now: later)
        #expect(ui.scheduleDate == later.addingTimeInterval(3600))
        // Pilihan pengguna yang belum lewat dipertahankan; yang sudah lewat diganti.
        ui.scheduleEnabled = true
        let chosen = later.addingTimeInterval(9000)
        ui.scheduleDate = chosen
        ui.refreshScheduleDate(now: later)
        #expect(ui.scheduleDate == chosen)
        ui.refreshScheduleDate(now: chosen)
        #expect(ui.scheduleDate == chosen.addingTimeInterval(3600))
    }

    @Test("scheduled links appear only where they belong")
    func scheduledFollowTheSidebar() {
        let (store, _) = makeStore()
        store.schedule(text: "https://x.com/a.zip\nhttps://x.com/b.mp4", at: Date().addingTimeInterval(3600))
        #expect(store.visibleScheduled.count == 2)
        store.selection = .category(.compressed)
        #expect(store.visibleScheduled.map(\.fileName) == ["a.zip"])
        #expect(store.deletionRequestForVisible()?.scheduledIDs == store.visibleScheduled.map(\.id))
        for selection in [SidebarSelection.category(.audio), .downloading, .paused, .completed, .failed] {
            store.selection = selection
            #expect(store.visibleScheduled.isEmpty)
        }
    }

    // MARK: Banyak tautan

    @Test("several links at once open no windows, now or on completion; a single link still does")
    func batchOpensNoWindows() {
        let (store, _) = makeStore()
        var started: [UInt64] = []
        store.onStarted = { started.append($0) }
        store.addLinks(from: "https://x.com/a.zip\nhttps://x.com/b.zip")
        #expect(started.isEmpty && store.items.count == 2)
        #expect(!store.showsCompletionWindow(1) && !store.showsCompletionWindow(2))
        store.addLinks(from: "https://x.com/c.zip")
        #expect(started == [3] && store.showsCompletionWindow(3))
    }

    // MARK: Pencarian dan urutan

    @Test("search matches the name or the site, and hidden downloads lose their selection")
    func search() {
        let (store, _) = makeStore(["Report.pdf", "movie.mp4"])
        store.add(urlString: "https://cdn.example.org/data.zip")
        store.selectAllVisible()
        store.searchText = " report "
        #expect(store.visibleItems.map(\.title) == ["Report.pdf"])
        #expect(store.selectedIDs == [1])
        #expect(store.deletionRequestForVisible()?.downloadIDs == [1])
        store.searchText = "example.org"
        #expect(store.visibleItems.map(\.title) == ["data.zip"])
        store.searchText = "  "
        #expect(store.visibleItems.count == 3 && !store.isSearching)
    }

    @Test("sorting changes the order shown and is remembered")
    func sorting() throws {
        let name = "odl-sort-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let (store, engine) = makeStore(["b.zip", "a10.zip", "a2.zip"], defaults: defaults)
        engine.update(1, total: 50)
        engine.update(2, total: 900)
        engine.update(3, downloaded: 100)
        store.refresh()
        #expect(store.displayedItems.map(\.id) == [3, 2, 1])
        store.sortOrder = .oldest
        #expect(store.displayedItems.map(\.id) == [1, 2, 3])
        store.sortOrder = .name
        #expect(store.displayedItems.map(\.title) == ["a2.zip", "a10.zip", "b.zip"])
        store.sortOrder = .size
        #expect(store.displayedItems.map(\.id) == [2, 3, 1])
        #expect(makeStore(defaults: defaults).0.sortOrder == .size)
    }

    // MARK: Tombol panah

    @Test("arrow keys move the selection and stop at the ends; shift extends it")
    func arrows() {
        let (store, _) = makeStore(["a", "b", "c"])  // di layar: 3, 2, 1
        #expect(store.moveSelection(by: 1) == 3)
        #expect(store.moveSelection(by: 1) == 2)
        #expect(store.moveSelection(by: 1, extending: true) == 1)
        #expect(store.selectedIDs == [2, 1])
        #expect(store.moveSelection(by: 1) == 1)
        #expect(store.selectedIDs == [1])
        store.select(2)
        #expect(store.moveSelection(by: -1) == 3)
        store.startSelecting()
        #expect(store.moveSelection(by: 1) == nil && store.selectedIDs == [3])
    }

    @Test("arrow keys with nothing to select do nothing")
    func arrowsOnEmptyList() {
        #expect(makeStore().0.moveSelection(by: 1) == nil)
    }

    // MARK: Tautan sumber

    @Test("the source link can be copied in this session but is never written to the history")
    func sourceLink() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let history = folder.appendingPathComponent("history.json")
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: folder, historyURL: history)
        store.add(urlString: "https://x.com/a.zip?token=secret")
        #expect(store.item(1)?.sourceURL?.absoluteString == "https://x.com/a.zip?token=secret")
        engine.update(1, state: .completed)
        store.refresh()

        let reopened = DownloadStore(engine: FakeEngine(), downloadsFolder: folder, historyURL: history)
        #expect(reopened.items.map(\.sourceURL) == [nil])
        #expect(try !String(contentsOf: history, encoding: .utf8).contains("secret"))
    }
}
