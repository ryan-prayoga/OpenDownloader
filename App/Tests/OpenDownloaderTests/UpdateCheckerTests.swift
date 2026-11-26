import Foundation
import Testing

@testable import OpenDownloader

@Suite("UpdateChecker")
struct UpdateCheckerTests {
    private static let page = "https://github.com/ryan-prayoga/OpenDownloader/releases/tag/v0.2.0"

    private static func release(tag: String = "v0.2.0", url: String = page, draft: Bool = false, prerelease: Bool = false) -> Data {
        Data(#"{"tag_name":"\#(tag)","html_url":"\#(url)","draft":\#(draft),"prerelease":\#(prerelease)}"#.utf8)
    }

    private final class Server {
        var status = 200
        var body = UpdateCheckerTests.release()
        var error: (any Error)?
        var requests: [URLRequest] = []
    }

    private func makeChecker(current: String = "0.1.0", server: Server, defaults: UserDefaults? = nil, now: @escaping () -> Date = Date.init) -> UpdateChecker {
        UpdateChecker(
            currentVersion: current, defaults: defaults ?? UserDefaults(suiteName: "odl-update-\(UUID().uuidString)")!, now: now
        ) { request in
            server.requests.append(request)
            if let error = server.error { throw error }
            return (server.body, server.status)
        }
    }

    @Test("versions compare numerically and reject anything that is not a version")
    func versions() throws {
        func v(_ text: String) throws -> AppVersion { try #require(AppVersion(text)) }
        #expect(try v("0.10.0") > v("0.9.1"))
        #expect(try v("v1.0") == v("1.0.0"))
        #expect(try v("1.0.1") > v("1"))
        for bad in ["", "v", "1.x", "1..2", "-1.0", "1.0-beta", "latest", "1.2.3.4.5"] { #expect(AppVersion(bad) == nil, "\(bad)") }
    }

    @Test("a newer release is offered with its page on GitHub")
    func newer() async {
        let server = Server()
        let checker = makeChecker(server: server)
        await checker.check()
        #expect(checker.state == .available(AvailableUpdate(version: "0.2.0", page: URL(string: Self.page)!)))
        #expect(server.requests.map { $0.url?.absoluteString } == ["https://api.github.com/repos/ryan-prayoga/OpenDownloader/releases/latest"])
        #expect(server.requests[0].value(forHTTPHeaderField: "User-Agent") == "OpenDownloader")
    }

    @Test("same or older releases, drafts and prereleases mean up to date")
    func upToDate() async {
        for body in [Self.release(tag: "v0.1.0"), Self.release(tag: "v0.0.9"), Self.release(draft: true), Self.release(prerelease: true)] {
            let server = Server()
            server.body = body
            let checker = makeChecker(server: server)
            await checker.check()
            #expect(checker.state == .upToDate)
        }
    }

    @Test("links outside this repository's releases are never offered")
    func untrustedLinks() async {
        for url in [
            "http://github.com/ryan-prayoga/OpenDownloader/releases/tag/v9",
            "https://evil.example/ryan-prayoga/OpenDownloader/releases/tag/v9",
            "https://github.com.evil.example/ryan-prayoga/OpenDownloader/releases/tag/v9",
            "https://github.com/someone/OpenDownloader/releases/tag/v9",
            "https://github.com/ryan-prayoga/OpenDownloader/releases/../../../someone/x",
            "file:///Applications/Calculator.app",
        ] {
            let server = Server()
            server.body = Self.release(tag: "v9.0.0", url: url)
            let checker = makeChecker(server: server)
            await checker.check()
            #expect(checker.state == .failed, "\(url)")
        }
    }

    @Test("no release yet, server errors, garbage and network failures are told apart")
    func failures() async {
        let server = Server()
        server.status = 404
        let checker = makeChecker(server: server)
        await checker.check()
        #expect(checker.state == .noRelease)
        server.status = 403
        await checker.check()
        #expect(checker.state == .failed)
        server.status = 200
        server.body = Data("<html>".utf8)
        await checker.check()
        #expect(checker.state == .failed)
        server.error = URLError(.notConnectedToInternet)
        await checker.check()
        #expect(checker.state == .failed)
    }

    @Test("automatic checks run at most once a day and can be turned off")
    func automatic() async {
        let server = Server()
        let defaults = UserDefaults(suiteName: "odl-update-\(UUID().uuidString)")!
        var date = Date(timeIntervalSince1970: 1_000_000)
        let checker = makeChecker(server: server, defaults: defaults, now: { date })
        await checker.checkIfDue()
        await checker.checkIfDue()
        #expect(server.requests.count == 1)
        date += 25 * 3600
        await checker.checkIfDue()
        #expect(server.requests.count == 2)
        defaults.set(false, forKey: AppSettings.automaticUpdateChecksKey)
        date += 25 * 3600
        await checker.checkIfDue()
        #expect(server.requests.count == 2)
    }
}
