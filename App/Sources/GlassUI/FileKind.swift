import Foundation

/// Jenis berkas menurut ekstensinya. Dipakai ikon berkas dan kategori sidebar.
public enum FileKind: String, CaseIterable, Sendable {
    case video, audio, compressed, programs, documents, other

    private static let extensions: [FileKind: Set<String>] = [
        .video: ["mp4", "m4v", "mkv", "mov", "avi", "webm", "flv", "wmv", "mpg", "mpeg", "ts", "3gp"],
        .audio: ["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "aiff", "wma"],
        .compressed: ["zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "zst", "tar"],
        .programs: ["dmg", "pkg", "iso", "app", "exe", "msi", "deb", "rpm", "apk", "ipa"],
        .documents: ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "csv", "epub", "pages", "numbers", "key", "md"],
    ]

    private static let kindByExtension: [String: FileKind] = Dictionary(
        extensions.flatMap { kind, list in list.map { ($0, kind) } }, uniquingKeysWith: { first, _ in first })

    public static func classify(fileName: String) -> FileKind {
        let ext = (fileName as NSString).pathExtension.lowercased()
        guard !ext.isEmpty else { return .other }
        return kindByExtension[ext] ?? .other
    }

    /// Teks format pada ikon, misalnya "MKV". `nil` kalau ekstensinya kosong atau lebih dari
    /// empat karakter, karena tidak terbaca pada ikon kecil.
    public static func formatLabel(fileName: String) -> String? {
        let ext = (fileName as NSString).pathExtension
        guard (1...4).contains(ext.count) else { return nil }
        return ext.uppercased()
    }

    public var symbolName: String {
        switch self {
        case .video: "film"
        case .audio: "music.note"
        case .compressed: "doc.zipper"
        case .programs: "shippingbox"
        case .documents: "doc.text"
        case .other: "doc"
        }
    }
}
