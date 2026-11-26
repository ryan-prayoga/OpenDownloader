import Foundation
import Testing

@testable import OpenDownloader

@Suite("TextImport")
struct TextImportTests {
    private func file(_ content: Data) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("odl-import-\(UUID().uuidString).txt")
        try content.write(to: url)
        return url
    }

    @Test("reads a list of links")
    func reads() throws {
        let url = try file(Data("https://a.com/1\nhttps://b.com/2\n".utf8))
        defer { try? FileManager.default.removeItem(at: url) }
        #expect(try TextImport.read(url, maxBytes: 1_000_000) == "https://a.com/1\nhttps://b.com/2\n")
    }

    @Test("files over the limit are refused before reading")
    func tooLarge() throws {
        let url = try file(Data(repeating: 0x61, count: 2_000))
        defer { try? FileManager.default.removeItem(at: url) }
        #expect(throws: TextImport.ImportError.self) { try TextImport.read(url, maxBytes: 1_000) }
    }

    @Test("invalid UTF-8 does not fail; links around it survive")
    func lossy() throws {
        var data = Data("https://a.com/1\n".utf8)
        data.append(contentsOf: [0xff, 0xfe, 0x0a])
        data.append(Data("https://b.com/2\n".utf8))
        let url = try file(data)
        defer { try? FileManager.default.removeItem(at: url) }
        let text = try TextImport.read(url, maxBytes: 1_000_000)
        #expect(URLInput.parse(text).map(\.absoluteString) == ["https://a.com/1", "https://b.com/2"])
    }

    @Test("a missing file is an error")
    func missing() {
        #expect(throws: (any Error).self) { try TextImport.read(URL(fileURLWithPath: "/nonexistent/odl.txt"), maxBytes: 100) }
    }
}
