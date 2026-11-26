import AppKit

/// Perilaku tingkat aplikasi: tetap hidup di menu bar saat jendela ditutup.
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
