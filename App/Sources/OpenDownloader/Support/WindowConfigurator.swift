import AppKit
import SwiftUI

/// Rentang lebar sidebar kiri.
enum SidebarWidth {
    static let minimum: CGFloat = 190
    static let ideal: CGFloat = 220
    static let maximum: CGFloat = 280
}

/// Membuat titlebar transparan dan menyatukan konten dengan area judul, sesuai desain Liquid Glass.
struct WindowConfigurator: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { ConfiguringView() }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class ConfiguringView: NSView {
        private var updateObserver: (any NSObjectProtocol)?
        private var sidebarObservation: NSKeyValueObservation?
        private weak var sidebar: NSSplitViewItem?

        private func reopenSidebar() {
            guard let sidebar, sidebar.isCollapsed else { return }
            sidebar.canCollapse = false
            sidebar.isCollapsed = false
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let updateObserver { NotificationCenter.default.removeObserver(updateObserver) }
            updateObserver = nil
            guard let window else { return }
            // Split view baru ada setelah SwiftUI menyusun isinya, dan SwiftUI bisa menulis ulang
            // setelannya, jadi diperiksa setiap jendela diperbarui.
            updateObserver = NotificationCenter.default.addObserver(
                forName: NSWindow.didUpdateNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    // SwiftUI memunculkan judul lagi, misalnya setelah sheet ditutup.
                    if let window = self?.window, window.titleVisibility != .hidden { window.titleVisibility = .hidden }
                    if let content = self?.window?.contentView { self?.keepSidebarOpen(in: content) }
                }
            }
            window.isRestorable = false
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.isMovableByWindowBackground = true
            window.styleMask.insert(.fullSizeContentView)
        }

        /// Sidebar kiri tidak punya tombol untuk membukanya lagi, jadi tidak boleh tetap terciut,
        /// misalnya karena garis pemisahnya diseret.
        private func keepSidebarOpen(in view: NSView) {
            if let sidebar {
                if sidebar.canCollapse { sidebar.canCollapse = false }
                // Tanpa ini sidebar bisa diseret sampai 140 pt dan nama menunya terpotong.
                if sidebar.minimumThickness != SidebarWidth.minimum { sidebar.minimumThickness = SidebarWidth.minimum }
                reopenSidebar()
                return
            }
            if let controller = (view as? NSSplitView)?.delegate as? NSSplitViewController,
               let sidebar = controller.splitViewItems.first(where: { $0.behavior == .sidebar }) {
                sidebar.canCollapse = false
                // SwiftUI bisa menyalakan lagi `canCollapse` lalu menciutkannya, jadi dibuka kembali.
                sidebarObservation = sidebar.observe(\.isCollapsed) { [weak self] _, _ in
                    // Ditunda: membuka kembali di tengah perubahan yang sedang berjalan diabaikan.
                    MainActor.assumeIsolated {
                        _ = Task { @MainActor in self?.reopenSidebar() }
                    }
                }
                self.sidebar = sidebar
                // Dengan `canCollapse` mati, sidebar muncul selebar 144 pt, bukan lebar idealnya.
                let splitView = controller.splitView
                if let width = splitView.arrangedSubviews.first?.frame.width, width < SidebarWidth.minimum {
                    Task { @MainActor in splitView.setPosition(SidebarWidth.ideal, ofDividerAt: 0) }
                }
                return
            }
            view.subviews.forEach { keepSidebarOpen(in: $0) }
        }
    }
}
