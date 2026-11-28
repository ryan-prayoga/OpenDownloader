import AppKit

/// Identitas jendela unduhan. ID unduhan mulai dari awal tiap aplikasi dibuka, sedangkan SwiftUI
/// bisa memulihkan jendela sesi lama; penanda sesi membuat jendela pulihan itu tidak menempel ke
/// unduhan baru (`NSWindow.isRestorable` tidak menghentikan pemulihan ini).
nonisolated struct DownloadWindowRef: Codable, Hashable {
    static let currentSession = UUID()

    var session = Self.currentSession
    var downloadID: UInt64

    /// `nil` untuk jendela dari sesi sebelumnya.
    var liveDownloadID: UInt64? { session == Self.currentSession ? downloadID : nil }
}

/// Membuka jendela milik satu unduhan dan menaruhnya di depan aplikasi lain.
final class DownloadWindowPresenter {
    static let sceneID = "download"

    /// `openWindow` dari SwiftUI, diisi oleh label menu bar saat aplikasi mulai.
    var openWindow: ((DownloadWindowRef) -> Void)? {
        didSet {
            let queued = waiting
            waiting = []
            queued.forEach(present)
        }
    }

    /// Unduhan yang dimulai sebelum UI siap (mis. extension membuka aplikasi lalu langsung mengirim).
    private var waiting: [UInt64] = []

    /// Unduhan yang jendelanya baru diminta dan belum muncul.
    private var pending: Set<UInt64> = []

    private struct WeakWindow {
        weak var window: NSWindow?
    }

    private var windows: [UInt64: WeakWindow] = [:]

    /// Unduhan selesai: munculkan jendelanya (juga kalau disembunyikan), atau tutup kalau tidak diminta.
    func completed(_ id: UInt64, show: Bool) {
        if show {
            present(id)
        } else {
            DispatchQueue.main.async { [weak self] in self?.windows[id]?.window?.close() }
        }
    }

    /// Ditunda ke putaran run loop berikutnya supaya pemanggil (balasan ke native host) tidak menunggu.
    func present(_ id: UInt64) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            // Sudah terbuka (mungkin diminimalkan): cukup dibawa ke depan.
            if let window = windows[id]?.window, window.isVisible || window.isMiniaturized {
                NSApplication.shared.activate(ignoringOtherApps: true)
                window.deminiaturize(nil)
                window.makeKeyAndOrderFront(nil)
                window.orderFrontRegardless()
                return
            }
            guard let openWindow else {
                waiting.append(id)
                return
            }
            pending.insert(id)
            openWindow(DownloadWindowRef(downloadID: id))
            // `activate()` bersifat kooperatif dan diabaikan saat Chrome yang di depan, padahal
            // unduhan dari extension justru datang saat itu.
            NSApplication.shared.activate(ignoringOtherApps: true)
        }
    }

    /// Dipanggil view jendela begitu terpasang di `NSWindow`.
    func windowAppeared(_ window: NSWindow, for id: UInt64) {
        windows[id] = WeakWindow(window: window)
        guard pending.remove(id) != nil else { return }
        // Setelah SwiftUI selesai menata jendela baru.
        DispatchQueue.main.async { [weak self] in
            self?.moveAside(window)
            window.makeKeyAndOrderFront(nil)
            window.orderFrontRegardless()
        }
    }

    /// Pindahkan jendela baru supaya tidak menutupi jendela unduhan lain yang sedang tampil.
    private func moveAside(_ window: NSWindow) {
        guard let screen = window.screen ?? NSScreen.main else { return }
        let others = windows.values.compactMap(\.window).filter { $0 !== window && $0.isVisible }.map(\.frame)
        if let origin = WindowPlacement.freeOrigin(for: window.frame, avoiding: others, in: screen.visibleFrame) {
            window.setFrameOrigin(origin)
        }
    }
}
