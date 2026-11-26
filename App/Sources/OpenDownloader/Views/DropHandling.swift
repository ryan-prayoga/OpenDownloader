import Foundation

/// Menerima tautan yang diseret dari browser atau teks yang berisi tautan.
enum DropHandling {
    /// `true` kalau ada tautan http(s) yang diterima.
    @MainActor
    static func handle(urls: [URL], into store: DownloadStore) -> Bool {
        handle(text: urls.map(\.absoluteString).joined(separator: "\n"), into: store)
    }

    @MainActor
    static func handle(text: String, into store: DownloadStore) -> Bool {
        store.addLinks(from: text) > 0
    }
}
