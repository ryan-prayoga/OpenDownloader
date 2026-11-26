import Foundation
import Testing

@testable import OpenDownloader

@Suite("URLInput")
struct URLInputTests {
    @Test("extracts every http(s) link, in order, without duplicates")
    func extracts() {
        let text = "  https://a.com/x \n\thttp://b.com/y\nhttps://a.com/x  https://c.com/z "
        #expect(URLInput.parse(text).map(\.absoluteString) == ["https://a.com/x", "http://b.com/y", "https://c.com/z"])
    }

    @Test("ignores other schemes and junk")
    func rejects() {
        let text = "javascript:alert(1) file:///etc/passwd ftp://x/y magnet:?xt=urn hello https:// https://ok.com/a"
        #expect(URLInput.parse(text).map(\.absoluteString) == ["https://ok.com/a"])
    }

    @Test("empty and whitespace input yield nothing")
    func empty() {
        #expect(URLInput.parse("").isEmpty)
        #expect(URLInput.parse(" \n\t ").isEmpty)
    }

    @Test("absurdly long links are rejected")
    func tooLong() {
        #expect(URLInput.parse("https://a.com/" + String(repeating: "x", count: 40_000)).isEmpty)
    }
}
