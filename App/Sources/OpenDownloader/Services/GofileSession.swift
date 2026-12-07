import Foundation
import WebKit

/// Tautan unduhan langsung gofile (`https://storeN.gofile.io/download/web/<id>/<nama>`).
///
/// Server hanya melayani tautan itu untuk akun (cookie `accountToken`) yang sudah membuka halaman
/// `gofile.io/d/<id>`: JavaScript halaman memanggil API konten dengan token situs, dan baru
/// sesudah itu akun boleh mengunduh. Tanpa itu server membalas 302 ke halaman HTML. Engine tidak
/// menjalankan JavaScript, jadi aplikasi membuka halamannya di web view tersembunyi.
nonisolated struct GofileLink: Equatable, Sendable {
    static let cookieName = "accountToken"

    let contentID: String
    let downloadURL: URL

    init?(url: URL) {
        guard url.scheme?.lowercased() == "https" || url.scheme?.lowercased() == "http",
            let host = url.host?.lowercased(), host == "gofile.io" || host.hasSuffix(".gofile.io")
        else { return nil }
        var parts = url.pathComponents.dropFirst()  // buang "/"
        guard parts.first == "download" else { return nil }
        parts = parts.dropFirst()
        if parts.first == "web" { parts = parts.dropFirst() }
        guard let id = parts.first, Self.isValidID(id) else { return nil }
        self.contentID = id
        self.downloadURL = url
    }

    /// Halaman yang membuka sesi akun untuk berkas ini.
    var pageURL: URL { URL(string: "https://gofile.io/d/\(contentID)")! }

    private static func isValidID(_ id: String) -> Bool {
        !id.isEmpty && id.count <= 64 && id.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
    }

    /// Apakah header `Cookie` sudah memuat `accountToken` berisi.
    static func hasAccountToken(in cookieHeader: String?) -> Bool {
        guard let cookieHeader else { return false }
        return cookieHeader.split(separator: ";").contains { pair in
            let parts = pair.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            return parts.count == 2 && parts[0] == cookieName && !parts[1].isEmpty
        }
    }

    /// Balasan yang menandakan server mau mengirim berkasnya (bukan redirect atau halaman HTML).
    static func isFileResponse(status: Int, contentType: String?) -> Bool {
        guard status == 200 || status == 206 else { return false }
        let essence = contentType?.split(separator: ";").first?.trimmingCharacters(in: .whitespaces).lowercased()
        return essence != "text/html"
    }
}

/// Mengambil sesi browser yang dibutuhkan situs agar sebuah tautan bisa diunduh.
protocol DownloadSessionResolving: Sendable {
    /// Nilai header `Cookie` yang membuat server mau mengirim berkas `link`.
    func cookieHeader(for link: GofileLink) async throws -> String
}

enum GofileSessionError: LocalizedError {
    case notAuthorised

    var errorDescription: String? {
        "Gofile did not authorise this download. The link may have expired or been removed."
    }
}

/// Membuka halaman gofile di web view tanpa jendela dan tanpa penyimpanan, menunggu sampai server
/// mau melayani berkasnya, lalu mengembalikan cookie akunnya.
final class GofileSessionResolver: DownloadSessionResolving {
    /// Batas total menunggu halaman dan sesinya siap.
    private let timeout: Duration
    private let pollInterval: Duration

    init(timeout: Duration = .seconds(45), pollInterval: Duration = .milliseconds(750)) {
        self.timeout = timeout
        self.pollInterval = pollInterval
    }

    func cookieHeader(for link: GofileLink) async throws -> String {
        let dataStore = WKWebsiteDataStore.nonPersistent()
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = dataStore
        let webView = WKWebView(frame: CGRect(x: 0, y: 0, width: 1024, height: 768), configuration: configuration)
        defer { webView.stopLoading() }
        webView.load(URLRequest(url: link.pageURL))

        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: timeout)
        while clock.now < deadline {
            try await Task.sleep(for: pollInterval)
            let cookies = await dataStore.httpCookieStore.allCookies()
            guard
                let token = cookies.first(where: {
                    $0.name == GofileLink.cookieName && $0.domain.hasSuffix("gofile.io") && !$0.value.isEmpty
                })?.value
            else { continue }
            // Token muncul sebelum halaman selesai mendaftarkan akunnya; tanya server sampai ia setuju.
            let header = "\(GofileLink.cookieName)=\(token)"
            if await Self.serverAccepts(cookieHeader: header, link: link) { return header }
        }
        throw GofileSessionError.notAuthorised
    }

    /// Meminta 1 byte pertama dengan cookie itu, tanpa mengikuti redirect.
    private static func serverAccepts(cookieHeader: String, link: GofileLink) async -> Bool {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpShouldSetCookies = false
        configuration.httpCookieStorage = nil
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }
        var request = URLRequest(url: link.downloadURL, timeoutInterval: 20)
        request.setValue("bytes=0-0", forHTTPHeaderField: "Range")
        request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        request.setValue(cookieHeader, forHTTPHeaderField: "Cookie")
        guard let (_, response) = try? await session.data(for: request, delegate: NoRedirects()),
            let http = response as? HTTPURLResponse
        else { return false }
        return GofileLink.isFileResponse(status: http.statusCode, contentType: http.value(forHTTPHeaderField: "Content-Type"))
    }
}

/// Redirect ke halaman HTML adalah jawaban "belum diizinkan", bukan berkasnya.
private nonisolated final class NoRedirects: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest
    ) async -> URLRequest? { nil }
}
