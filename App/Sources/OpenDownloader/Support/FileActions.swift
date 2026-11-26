import AppKit

/// Membuka berkas atau menampilkannya di Finder.
enum FileActions {
    /// Menampilkan `url` di Finder; kalau berkasnya belum ada (unduhan belum selesai), folder induknya.
    static func reveal(_ url: URL) {
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else {
            NSWorkspace.shared.open(url.deletingLastPathComponent())
        }
    }

    static func open(_ url: URL) {
        NSWorkspace.shared.open(url)
    }
}
