import AppKit
import SwiftUI

/// Lapisan tembus pandang untuk menyeret berkas yang sudah selesai ke Finder atau aplikasi lain.
///
/// AppKit, bukan `.onDrag`: yang itu hanya menawarkan salinan, sedangkan di sini Finder harus boleh
/// memindahkan, dan aplikasi perlu tahu ke mana berkasnya pergi.
struct FileDragHandle: NSViewRepresentable {
    let file: URL
    /// Klik biasa tanpa menyeret.
    var onClick: () -> Void = {}
    /// Lokasi baru setelah berkasnya dipindah.
    let onMoved: (URL) -> Void

    func makeNSView(context: Context) -> DragView { DragView() }

    func updateNSView(_ view: DragView, context: Context) {
        view.file = file
        view.onClick = onClick
        view.onMoved = onMoved
    }

    final class DragView: NSView, NSDraggingSource {
        var file: URL?
        var onClick: () -> Void = {}
        var onMoved: (URL) -> Void = { _ in }
        private var mouseDown: NSEvent?
        private var tracker: MovedFileTracker?

        override var mouseDownCanMoveWindow: Bool { false }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

        /// Hanya klik kiri yang ditangkap; tooltip, menu klik kanan, dan scroll milik view di bawahnya.
        override func hitTest(_ point: NSPoint) -> NSView? {
            switch NSApp.currentEvent?.type {
            case .leftMouseDown, .leftMouseDragged, .leftMouseUp: super.hitTest(point)
            default: nil
            }
        }

        override func mouseDown(with event: NSEvent) { mouseDown = event }

        override func mouseUp(with event: NSEvent) {
            if mouseDown != nil { onClick() }
            mouseDown = nil
        }

        override func mouseDragged(with event: NSEvent) {
            guard let start = mouseDown, let file,
                  hypot(event.locationInWindow.x - start.locationInWindow.x,
                        event.locationInWindow.y - start.locationInWindow.y) > 3,
                  let tracker = MovedFileTracker(file)
            else { return }
            mouseDown = nil
            self.tracker = tracker
            let item = NSDraggingItem(pasteboardWriter: file as NSURL)
            let center = convert(start.locationInWindow, from: nil)
            item.setDraggingFrame(
                NSRect(x: center.x - 24, y: center.y - 24, width: 48, height: 48),
                contents: NSWorkspace.shared.icon(forFile: file.path))
            beginDraggingSession(with: [item], event: start, source: self)
        }

        /// Di dalam aplikasi sendiri tidak ada tempat menaruhnya.
        func draggingSession(
            _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
        ) -> NSDragOperation {
            context == .outsideApplication ? [.move, .copy, .link, .generic] : []
        }

        func draggingSession(_ session: NSDraggingSession, endedAt point: NSPoint, operation: NSDragOperation) {
            guard let tracker, !operation.isEmpty else { return }
            self.tracker = nil
            // Handler ditangkap sekarang: view ini bisa sudah hilang saat Finder selesai.
            Task { [onMoved] in
                if let moved = await tracker.newLocation() { onMoved(moved) }
            }
        }
    }
}

/// Menemukan lagi berkas yang dipindah aplikasi lain. Finder tidak memberi tahu tujuannya, tetapi
/// bookmark mengikuti berkasnya selama masih di disk yang sama.
struct MovedFileTracker {
    private let file: URL
    private let bookmark: Data

    /// `nil` kalau berkasnya sudah tidak ada.
    init?(_ file: URL) {
        guard FileManager.default.fileExists(atPath: file.path), let bookmark = try? file.bookmarkData() else { return nil }
        self.file = file
        self.bookmark = bookmark
    }

    /// Lokasi barunya, atau `nil` kalau hanya disalin, dibuang ke Trash, atau pindah ke disk lain.
    /// Menunggu, karena Finder bisa masih menanyakan soal nama yang sama.
    func newLocation(attempts: Int = 120, every interval: Duration = .milliseconds(500)) async -> URL? {
        for _ in 0..<attempts {
            if !FileManager.default.fileExists(atPath: file.path) {
                var isStale = false
                guard let url = try? URL(
                    resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutMounting],
                    bookmarkDataIsStale: &isStale),
                    FileManager.default.fileExists(atPath: url.path), !url.pathComponents.contains(".Trash")
                else { return nil }
                return url
            }
            try? await Task.sleep(for: interval)
        }
        return nil
    }
}
