import Foundation

/// Kategori di sidebar, ditentukan dari ekstensi berkas.
enum DownloadCategory: String, CaseIterable, Identifiable, Hashable {
    case video, audio, compressed, programs, documents, other

    var id: String { rawValue }

    var title: String {
        switch self {
        case .video: "Video"
        case .audio: "Audio"
        case .compressed: "Compressed"
        case .programs: "Programs"
        case .documents: "Documents"
        case .other: "Other"
        }
    }

    var symbolName: String {
        switch self {
        case .video: "film"
        case .audio: "music.note"
        case .compressed: "doc.zipper"
        case .programs: "shippingbox"
        case .documents: "doc.text"
        case .other: "tray"
        }
    }

    private static let extensions: [DownloadCategory: Set<String>] = [
        .video: ["mp4", "m4v", "mkv", "mov", "avi", "webm", "flv", "wmv", "mpg", "mpeg", "ts", "3gp"],
        .audio: ["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "aiff", "wma"],
        .compressed: ["zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "zst", "tar"],
        .programs: ["dmg", "pkg", "iso", "app", "exe", "msi", "deb", "rpm", "apk", "ipa"],
        .documents: ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "csv", "epub", "pages", "numbers", "key", "md"],
    ]

    static func classify(fileName: String) -> DownloadCategory {
        let ext = (fileName as NSString).pathExtension.lowercased()
        guard !ext.isEmpty else { return .other }
        return extensions.first { $0.value.contains(ext) }?.key ?? .other
    }
}

/// Pilihan di sidebar.
enum SidebarSelection: Hashable {
    case all, downloading, paused, completed, failed
    case category(DownloadCategory)
}
