import Foundation
import GlassUI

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

    static func classify(fileName: String) -> DownloadCategory {
        switch FileKind.classify(fileName: fileName) {
        case .video: .video
        case .audio: .audio
        case .compressed: .compressed
        case .programs: .programs
        case .documents: .documents
        case .other: .other
        }
    }
}

/// Pilihan di sidebar.
enum SidebarSelection: Hashable {
    case all, downloading, paused, completed, failed
    case category(DownloadCategory)
}
