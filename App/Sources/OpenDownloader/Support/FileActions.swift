import AppKit

/// Membuka berkas atau menampilkannya di Finder.
enum FileActions {
    /// Menampilkan `url` di Finder; kalau berkasnya belum ada (unduhan belum selesai), folder induknya.
    static func reveal(_ url: URL) {
        let folder = url.deletingLastPathComponent()
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else if !NSWorkspace.shared.open(folder) {
            report("The folder “\(folder.lastPathComponent)” can’t be found.", "It may have been moved, renamed, or deleted.")
        }
    }

    static func open(_ url: URL) {
        let name = url.lastPathComponent
        if !FileManager.default.fileExists(atPath: url.path) {
            report("“\(name)” can’t be found.", "It may have been moved, renamed, or deleted.")
        } else if !NSWorkspace.shared.open(url) {
            report("“\(name)” can’t be opened.", "No app on this Mac can open this file.")
        }
    }

    static func copyLink(_ url: URL) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
    }

    /// `NSAlert`, bukan alert SwiftUI: dipanggil juga dari popover dan notifikasi tanpa jendela.
    /// Lewat run loop, bukan antrean utama: alert modal di dalam antrean itu menahan polling unduhan.
    private static func report(_ title: String, _ message: String) {
        RunLoop.main.perform {
            MainActor.assumeIsolated {
                let alert = NSAlert()
                alert.alertStyle = .warning
                alert.messageText = title
                alert.informativeText = message
                NSApplication.shared.activate(ignoringOtherApps: true)
                alert.runModal()
            }
        }
    }
}
