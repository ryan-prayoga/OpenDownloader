import AppKit
import OSLog
import ServiceManagement

/// Perilaku tingkat aplikasi: tetap hidup di menu bar saat jendela ditutup.
final class AppDelegate: NSObject, NSApplicationDelegate {
    private static let configuredLoginKey = "configuredLoginItem"
    private let logger = Logger(subsystem: "dev.opendownloader.app", category: "LoginItem")

    func applicationDidFinishLaunching(_ notification: Notification) {
        let installDirectory = Bundle.main.bundleURL.deletingLastPathComponent().standardizedFileURL.path
        let userApplications = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path
        let defaults = UserDefaults.standard
        guard installDirectory == "/Applications" || installDirectory == userApplications,
              !defaults.bool(forKey: Self.configuredLoginKey) else { return }

        // Daftarkan sekali, supaya pilihan pengguna di Login Items tetap dihormati.
        let service = SMAppService.mainApp
        do {
            let status = service.status
            if status != .enabled && status != .requiresApproval {
                try service.register()
            }
            defaults.set(true, forKey: Self.configuredLoginKey)
            logger.notice("Login item status: \(service.status.rawValue)")
        } catch {
            logger.error("Login item registration failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
