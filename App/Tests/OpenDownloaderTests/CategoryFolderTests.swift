import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

@Suite("Category folders")
struct CategoryFolderTests {
    private func makeBase() throws -> URL {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("odl-cat-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        return base
    }

    private func makeStore(_ base: URL, sorted: Bool = true) -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: base)
        store.sortsIntoCategoryFolders = sorted
        return (store, engine)
    }

    private func relative(_ engine: FakeEngine, _ base: URL) -> [String] {
        engine.specs.map { String($0.destPath.dropFirst(base.path.count + 1)) }
    }

    private func isFolder(_ url: URL) -> Bool {
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory) && isDirectory.boolValue
    }

    @Test("each download goes into its category folder, created on first use")
    func sorted() throws {
        let base = try makeBase()
        let (store, engine) = makeStore(base)
        for name in ["a.mp4", "b.mp3", "c.rar", "d.ipa", "e.pdf", "f.bin"] { store.add(urlString: "https://x.com/\(name)") }
        #expect(relative(engine, base) == [
            "Video/a.mp4", "Audio/b.mp3", "Compressed/c.rar", "Programs/d.ipa", "Documents/e.pdf", "Other/f.bin",
        ])
        for category in DownloadCategory.allCases {
            #expect(isFolder(base.appendingPathComponent(category.title)), "\(category.title)")
        }
    }

    @Test("only the folders that are needed are created")
    func onDemand() throws {
        let base = try makeBase()
        let (store, _) = makeStore(base)
        store.add(urlString: "https://x.com/a.zip")
        #expect(try FileManager.default.contentsOfDirectory(atPath: base.path) == ["Compressed"])
    }

    @Test("an existing folder is reused and its files are never overwritten")
    func existing() throws {
        let base = try makeBase()
        let video = base.appendingPathComponent("Video")
        try FileManager.default.createDirectory(at: video, withIntermediateDirectories: true)
        try Data("lama".utf8).write(to: video.appendingPathComponent("a.mp4"))
        let (store, engine) = makeStore(base)
        store.add(urlString: "https://x.com/a.mp4")
        #expect(relative(engine, base) == ["Video/a (1).mp4"])
        #expect(try String(contentsOf: video.appendingPathComponent("a.mp4"), encoding: .utf8) == "lama")
    }

    @Test("browser downloads and audio from video pages are sorted by the final file name")
    func fromBrowser() throws {
        let base = try makeBase()
        let (store, engine) = makeStore(base)
        _ = try store.addFromHost(
            IpcAddRequest(url: "https://x.com/download?id=9", filename: "Game.ipa", referrer: nil, cookies: nil, userAgent: nil))
        store.add(urlString: "https://www.youtube.com/watch?v=jNQXAC9IVRw", audio: .m4a)
        store.add(urlString: "https://www.youtube.com/watch?v=abc")
        #expect(relative(engine, base) == ["Programs/Game.ipa", "Audio/youtube-jNQXAC9IVRw.m4a", "Video/youtube-abc.mp4"])
    }

    @Test("a plain file in the way of a category folder is left alone and the main folder is used")
    func blocked() throws {
        let base = try makeBase()
        try Data("bukan folder".utf8).write(to: base.appendingPathComponent("Video"))
        let (store, engine) = makeStore(base)
        store.add(urlString: "https://x.com/a.mp4")
        #expect(relative(engine, base) == ["a.mp4"])
        #expect(try String(contentsOf: base.appendingPathComponent("Video"), encoding: .utf8) == "bukan folder")
    }

    @Test("turned off, everything goes straight into the chosen folder")
    func turnedOff() throws {
        let base = try makeBase()
        let (store, engine) = makeStore(base, sorted: false)
        store.add(urlString: "https://x.com/a.mp4")
        #expect(relative(engine, base) == ["a.mp4"])
        #expect(try FileManager.default.contentsOfDirectory(atPath: base.path).isEmpty)
    }

    @Test("sorting is on unless the user turned it off")
    func setting() {
        let defaults = UserDefaults(suiteName: "odl-sort-\(UUID().uuidString)")!
        #expect(AppSettings(defaults: defaults).sortIntoCategoryFolders)
        defaults.set(false, forKey: AppSettings.sortIntoCategoryFoldersKey)
        #expect(!AppSettings(defaults: defaults).sortIntoCategoryFolders)
    }
}
