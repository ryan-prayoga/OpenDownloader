import Testing

@testable import GlassUI

@Suite("FileKind")
struct FileKindTests {
    @Test("kind follows the extension regardless of case")
    func classify() {
        #expect(FileKind.classify(fileName: "episode.MKV") == .video)
        #expect(FileKind.classify(fileName: "setup.dmg") == .programs)
        #expect(FileKind.classify(fileName: "arsip.tar.gz") == .compressed)
        #expect(FileKind.classify(fileName: "tanpa-ekstensi") == .other)
    }

    @Test("format label is shown only when it fits the icon")
    func formatLabel() {
        #expect(FileKind.formatLabel(fileName: "episode.mkv") == "MKV")
        #expect(FileKind.formatLabel(fileName: "laporan.docx") == "DOCX")
        #expect(FileKind.formatLabel(fileName: "file.torrent") == nil)
        #expect(FileKind.formatLabel(fileName: "tanpa-ekstensi") == nil)
    }
}
