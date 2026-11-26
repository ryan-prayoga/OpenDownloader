import Foundation

/// Mengambil tautan http(s) dari teks bebas (clipboard, drag and drop).
enum URLInput {
    /// Batas panjang satu tautan; sama dengan batas di host dan engine.
    static let maxLength = 32 * 1024

    static func parse(_ text: String) -> [URL] {
        var seen = Set<String>()
        var result: [URL] = []
        for token in text.split(whereSeparator: \.isWhitespace) {
            let candidate = String(token)
            guard candidate.utf8.count <= maxLength,
                let url = URL(string: candidate),
                let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
                let host = url.host(percentEncoded: false), !host.isEmpty,
                seen.insert(url.absoluteString).inserted
            else { continue }
            result.append(url)
        }
        return result
    }
}
