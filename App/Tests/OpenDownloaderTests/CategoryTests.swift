import CoreBridge
import Testing

@testable import OpenDownloader

@Suite("DownloadCategory")
struct CategoryTests {
    @Test("classifies by extension, case-insensitively", arguments: [
        ("a.MP4", DownloadCategory.video), ("movie.mkv", .video), ("clip.mov", .video),
        ("song.flac", .audio), ("track.M4A", .audio), ("voice.mp3", .audio),
        ("x.zip", .compressed), ("backup.tar.gz", .compressed), ("x.7z", .compressed), ("x.rar", .compressed),
        ("Installer.dmg", .programs), ("a.pkg", .programs), ("disc.iso", .programs),
        ("r.pdf", .documents), ("r.DOCX", .documents), ("sheet.xlsx", .documents), ("book.epub", .documents),
        ("noext", .other), ("a.unknownext", .other), (".hidden", .other), ("trailingdot.", .other),
    ] as [(String, DownloadCategory)])
    func classify(name: String, expected: DownloadCategory) {
        #expect(DownloadCategory.classify(fileName: name) == expected)
    }
}
