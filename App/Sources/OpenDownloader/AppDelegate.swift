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

    /// Diisi `AppModel`; `nil` = tidak ada unduhan yang berjalan.
    static var quitPrompt: (_ isAutomatic: Bool) -> QuitPrompt? = { _ in nil }
    /// Aplikasi sedang ditutup oleh aksi "setelah selesai", bukan oleh pengguna.
    static var isQuittingAutomatically = false

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        // Log out, restart, dan shut down menyertakan alasan di Apple event-nya.
        let isSessionEnding = NSAppleEventManager.shared().currentAppleEvent?
            .attributeDescriptor(forKeyword: AEKeyword(kAEQuitReason)) != nil
        guard let prompt = Self.quitPrompt(Self.isQuittingAutomatically || isSessionEnding) else { return .terminateNow }

        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = prompt.title
        alert.informativeText = prompt.message
        // Return membatalkan: Quit yang tidak disengaja tidak boleh menghentikan unduhan.
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Quit").hasDestructiveAction = true
        sender.activate(ignoringOtherApps: true)
        return alert.runModal() == .alertSecondButtonReturn ? .terminateNow : .terminateCancel
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
