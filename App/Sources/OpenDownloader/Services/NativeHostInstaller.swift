import CryptoKit
import Foundation

/// Menulis manifest Native Messaging host supaya extension bisa bicara ke aplikasi, tanpa perlu
/// `scripts/install-native-host.sh` (pengguna yang memasang dari DMG tidak punya repo).
struct NativeHostInstaller {
    static let hostName = "com.opendownloader.chrome_host"
    /// Dari field `key` di `chrome-extension/manifest.json`; dicocokkan oleh tes.
    static let extensionID = "jolkcoggmnijojigdpimplhfplkiifno"

    enum Browser: CaseIterable, Identifiable {
        case chrome, brave, edge, chromium

        var id: Self { self }

        var name: String {
            switch self {
            case .chrome: "Google Chrome"
            case .brave: "Brave"
            case .edge: "Microsoft Edge"
            case .chromium: "Chromium"
            }
        }

        /// Folder data browser di dalam Application Support.
        var folder: String {
            switch self {
            case .chrome: "Google/Chrome"
            case .brave: "BraveSoftware/Brave-Browser"
            case .edge: "Microsoft Edge"
            case .chromium: "Chromium"
            }
        }
    }

    enum Status: Equatable {
        case notInstalled
        case installed
        /// Terpasang tapi menunjuk salinan aplikasi lain.
        case pointsElsewhere(String)
    }

    enum Failure: Error, Equatable, LocalizedError {
        case hostMissing, temporaryLocation, noBrowser

        var errorDescription: String? {
            switch self {
            case .hostMissing: "The browser helper is missing from this copy of OpenDownloader."
            case .temporaryLocation: "Move OpenDownloader to the Applications folder, open it from there, then try again."
            case .noBrowser: "No supported browser was found (Chrome, Brave, Edge, or Chromium)."
            }
        }
    }

    let supportDirectory: URL
    let hostBinary: URL

    /// Milik pengguna ini, dengan host di dalam bundel yang sedang berjalan.
    static var current: NativeHostInstaller {
        NativeHostInstaller(
            supportDirectory: URL.applicationSupportDirectory,
            hostBinary: Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/opendownloader-host"))
    }

    var detectedBrowsers: [Browser] {
        Browser.allCases.filter {
            var isDirectory: ObjCBool = false
            let path = supportDirectory.appendingPathComponent($0.folder).path
            return FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory) && isDirectory.boolValue
        }
    }

    private func manifestURL(_ browser: Browser) -> URL {
        supportDirectory.appendingPathComponent("\(browser.folder)/NativeMessagingHosts/\(Self.hostName).json")
    }

    func status(of browser: Browser) -> Status {
        guard let data = try? Data(contentsOf: manifestURL(browser)),
            let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let path = json["path"] as? String
        else { return .notInstalled }
        return path == hostBinary.path ? .installed : .pointsElsewhere(path)
    }

    /// Pasang untuk semua browser yang terdeteksi; mengembalikan daftarnya.
    @discardableResult
    func install() throws -> [Browser] {
        // Path di image disk atau salinan "translocated" hilang begitu image dilepas atau app ditutup.
        let path = hostBinary.path
        guard !path.hasPrefix("/Volumes/"), !path.contains("/AppTranslocation/") else { throw Failure.temporaryLocation }
        guard FileManager.default.isExecutableFile(atPath: path) else { throw Failure.hostMissing }
        let browsers = detectedBrowsers
        guard !browsers.isEmpty else { throw Failure.noBrowser }

        let manifest: [String: Any] = [
            "name": Self.hostName,
            "description": "OpenDownloader Chrome Native Messaging Host",
            "path": path,
            "type": "stdio",
            "allowed_origins": ["chrome-extension://\(Self.extensionID)/"],
        ]
        let data = try JSONSerialization.data(
            withJSONObject: manifest, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        for browser in browsers {
            let url = manifestURL(browser)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url, options: .atomic)
        }
        return browsers
    }

    /// ID extension Chrome: 32 digit heksa pertama SHA-256 kunci publik, dipetakan 0-f ke a-p.
    static func extensionID(forPublicKey key: Data) -> String {
        let letters = Array("abcdefghijklmnop")
        return String(SHA256.hash(data: key).prefix(16).flatMap { [letters[Int($0 >> 4)], letters[Int($0 & 0x0F)]] })
    }
}
