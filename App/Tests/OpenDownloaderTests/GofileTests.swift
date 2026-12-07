import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

@Suite("Gofile")
struct GofileTests {
    private let direct =
        "https://store10.gofile.io/download/web/e3e0df35-c710-4847-a7f6-52bd9c460a65/WIN10.PRO.22H2.U27.X64.(WPE).GS.MAy25.kuyhAa.7z"

    // MARK: Mengenali tautan

    @Test("a direct download link yields the content id and the page that opens its session")
    func parsesDirectLink() throws {
        let link = try #require(GofileLink(url: URL(string: direct)!))
        #expect(link.contentID == "e3e0df35-c710-4847-a7f6-52bd9c460a65")
        #expect(link.pageURL.absoluteString == "https://gofile.io/d/e3e0df35-c710-4847-a7f6-52bd9c460a65")
        #expect(link.downloadURL.absoluteString == direct)
    }

    @Test("only gofile download links match")
    func ignoresOtherLinks() {
        for text in [
            "https://gofile.io/d/e3e0df35",
            "https://gofile.io.evil.test/download/web/abc/file.zip",
            "https://notgofile.io/download/web/abc/file.zip",
            "https://store1.gofile.io/download/web/",
            "https://store1.gofile.io/other/web/abc/file.zip",
            "https://example.com/download/web/abc/file.zip",
            "https://store1.gofile.io/download/web/a%20b/file.zip",
        ] {
            #expect(GofileLink(url: URL(string: text)!) == nil, "\(text)")
        }
    }

    @Test("hosts match case-insensitively and the web segment is optional")
    func hostAndPathVariants() {
        #expect(GofileLink(url: URL(string: "https://STORE1.GoFile.io/download/web/abc123/f.zip")!)?.contentID == "abc123")
        #expect(GofileLink(url: URL(string: "https://store1.gofile.io/download/abc123/f.zip")!)?.contentID == "abc123")
    }

    // MARK: Cookie dan respons

    @Test("the account token is found among other cookies and nowhere else")
    func detectsToken() {
        #expect(GofileLink.hasAccountToken(in: "accountToken=abc"))
        #expect(GofileLink.hasAccountToken(in: "a=1; accountToken=abc; b=2"))
        #expect(!GofileLink.hasAccountToken(in: "a=1; myaccountToken=abc"))
        #expect(!GofileLink.hasAccountToken(in: "accountToken="))
        #expect(!GofileLink.hasAccountToken(in: nil))
    }

    @Test("only a real file response proves the session is authorised")
    func acceptsFileResponses() {
        #expect(GofileLink.isFileResponse(status: 206, contentType: "application/x-7z-compressed"))
        #expect(GofileLink.isFileResponse(status: 200, contentType: nil))
        #expect(!GofileLink.isFileResponse(status: 302, contentType: "text/html; charset=utf-8"))
        #expect(!GofileLink.isFileResponse(status: 200, contentType: "Text/HTML"))
        #expect(!GofileLink.isFileResponse(status: 404, contentType: "application/json"))
    }

    // MARK: Store

    private struct FakeResolver: DownloadSessionResolving {
        var result: Result<String, any Error>
        func cookieHeader(for link: GofileLink) async throws -> String { try result.get() }
    }

    private func makeStore(_ resolver: (any DownloadSessionResolving)?) -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        let store = DownloadStore(engine: engine, downloadsFolder: URL(fileURLWithPath: "/tmp/dl"), fileExists: { _ in false })
        store.sessionResolver = resolver
        return (store, engine)
    }

    /// Resolusi berjalan di Task latar belakang; tunggu sampai kondisinya terpenuhi.
    private func settle(_ condition: () -> Bool) async {
        for _ in 0..<200 where !condition() { try? await Task.sleep(for: .milliseconds(10)) }
    }

    @Test("a gofile link is added with the resolved session cookie")
    func addsWithCookie() async {
        let (store, engine) = makeStore(FakeResolver(result: .success("accountToken=TOK")))
        #expect(store.add(urlString: direct))
        await settle { engine.specs.count == 1 }
        #expect(engine.specs.count == 1)
        #expect(engine.specs.first?.url == direct)
        #expect(engine.specs.first?.headers.map(\.name) == ["Cookie"])
        #expect(engine.specs.first?.headers.map(\.value) == ["accountToken=TOK"])
        #expect(store.lastError == nil)
    }

    @Test("a failed resolution adds nothing and tells the user why")
    func failureReportsError() async {
        struct Boom: LocalizedError { var errorDescription: String? { "boom" } }
        let (store, engine) = makeStore(FakeResolver(result: .failure(Boom())))
        #expect(store.add(urlString: direct))
        await settle { store.lastError != nil }
        #expect(store.lastError == "boom")
        #expect(engine.specs.isEmpty)
    }

    @Test("other links skip the resolver and are added at once")
    func otherLinksAreUntouched() {
        let (store, engine) = makeStore(FakeResolver(result: .failure(CancellationError())))
        #expect(store.add(urlString: "https://x.com/a.zip"))
        #expect(engine.specs.count == 1)
        #expect(engine.specs[0].headers.isEmpty)
    }

    @Test("without a resolver a gofile link is added as before")
    func noResolverKeepsOldBehaviour() {
        let (store, engine) = makeStore(nil)
        #expect(store.add(urlString: direct))
        #expect(engine.specs.count == 1)
    }
}
