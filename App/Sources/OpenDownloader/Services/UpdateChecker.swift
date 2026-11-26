import Foundation
import Observation

/// Versi rilis `1.2.3` (boleh berawalan `v`).
struct AppVersion: Comparable {
    private let parts: [Int]

    init?(_ text: String) {
        let body = text.hasPrefix("v") ? String(text.dropFirst()) : text
        let pieces = body.split(separator: ".", omittingEmptySubsequences: false)
        let numbers = pieces.compactMap { piece in piece.allSatisfy(\.isNumber) ? Int(piece) : nil }
        guard (1...4).contains(pieces.count), numbers.count == pieces.count else { return nil }
        // `1.0` sama dengan `1.0.0`.
        parts = numbers + Array(repeating: 0, count: 4 - numbers.count)
    }

    static func < (lhs: AppVersion, rhs: AppVersion) -> Bool {
        lhs.parts.lexicographicallyPrecedes(rhs.parts)
    }
}

struct AvailableUpdate: Equatable {
    let version: String
    let page: URL
}

/// Memberi tahu kalau ada rilis baru di GitHub. Tidak mengunduh atau memasang apa pun: pengguna
/// membuka halaman rilis dan memasang sendiri.
@Observable
final class UpdateChecker {
    static let repository = "ryan-prayoga/OpenDownloader"
    static let releasesPage = URL(string: "https://github.com/\(repository)/releases")!
    private static let latestRelease = URL(string: "https://api.github.com/repos/\(repository)/releases/latest")!
    private static let lastCheckKey = "lastUpdateCheck"
    private static let interval: TimeInterval = 24 * 3600

    enum State: Equatable {
        case idle, checking, upToDate, noRelease, failed
        case available(AvailableUpdate)
    }

    typealias Fetch = (URLRequest) async throws -> (Data, Int)

    private(set) var state: State = .idle
    /// Pengguna menutup pemberitahuan untuk sesi ini.
    var bannerDismissed = false
    let currentVersion: String

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private let fetch: Fetch

    init(
        currentVersion: String, defaults: UserDefaults = .standard, now: @escaping () -> Date = Date.init,
        fetch: @escaping Fetch = UpdateChecker.download
    ) {
        self.currentVersion = currentVersion
        self.defaults = defaults
        self.now = now
        self.fetch = fetch
    }

    var availableUpdate: AvailableUpdate? {
        if case .available(let update) = state { update } else { nil }
    }

    /// Pemeriksaan otomatis: paling sering sekali sehari, bisa dimatikan di Settings.
    func checkIfDue() async {
        guard AppSettings(defaults: defaults).automaticUpdateChecks else { return }
        if let last = defaults.object(forKey: Self.lastCheckKey) as? Date, now().timeIntervalSince(last) < Self.interval {
            return
        }
        await check()
    }

    func check() async {
        guard state != .checking else { return }
        state = .checking
        defaults.set(now(), forKey: Self.lastCheckKey)
        var request = URLRequest(url: Self.latestRelease, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 15)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("OpenDownloader", forHTTPHeaderField: "User-Agent")
        do {
            let (data, status) = try await fetch(request)
            state = Self.evaluate(data: data, status: status, current: currentVersion)
        } catch {
            state = .failed
        }
    }

    private static func evaluate(data: Data, status: Int, current: String) -> State {
        if status == 404 { return .noRelease }
        struct Release: Decodable {
            let tag_name: String
            let html_url: String
            let draft: Bool
            let prerelease: Bool
        }
        guard status == 200, let release = try? JSONDecoder().decode(Release.self, from: data) else { return .failed }
        if release.draft || release.prerelease { return .upToDate }
        guard let latest = AppVersion(release.tag_name), let installed = AppVersion(current) else { return .failed }
        guard latest > installed else { return .upToDate }
        guard let page = trustedPage(release.html_url) else { return .failed }
        let version = release.tag_name.hasPrefix("v") ? String(release.tag_name.dropFirst()) : release.tag_name
        return .available(AvailableUpdate(version: version, page: page))
    }

    /// Tautan dari balasan hanya dibuka kalau memang halaman rilis repo ini.
    private static func trustedPage(_ text: String) -> URL? {
        guard let url = URL(string: text), url.scheme == "https", url.host() == "github.com",
            url.path().hasPrefix("/\(repository)/releases/"), !url.path().contains("..")
        else { return nil }
        return url
    }

    static func download(_ request: URLRequest) async throws -> (Data, Int) {
        let (data, response) = try await URLSession.shared.data(for: request)
        return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
    }
}
