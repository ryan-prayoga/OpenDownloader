import AppKit
import UserNotifications

/// Notifikasi saat unduhan selesai, dengan aksi "Open" dan "Show in Finder".
///
/// `UNUserNotificationCenter` hanya bisa dipakai dari bundel `.app`; saat dijalankan sebagai
/// program biasa (mis. `swift run`) layanan ini menonaktifkan diri.
final class NotificationService: NSObject, UNUserNotificationCenterDelegate {
    private nonisolated static let categoryID = "download.completed"
    private nonisolated static let openAction = "download.open"
    private nonisolated static let revealAction = "download.reveal"
    private nonisolated static let pathKey = "path"

    private var isAvailable: Bool {
        Bundle.main.bundleURL.pathExtension == "app" && Bundle.main.bundleIdentifier != nil
    }

    func configure() {
        guard isAvailable else { return }
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let open = UNNotificationAction(identifier: Self.openAction, title: "Open", options: [.foreground])
        let reveal = UNNotificationAction(identifier: Self.revealAction, title: "Show in Finder", options: [.foreground])
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Self.categoryID, actions: [open, reveal], intentIdentifiers: [])
        ])
    }

    func requestAuthorization() {
        guard isAvailable else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    func notifyCompleted(_ item: DownloadItem) {
        guard isAvailable else { return }
        let content = UNMutableNotificationContent()
        content.title = "Download complete"
        content.body = item.title
        content.sound = .default
        content.categoryIdentifier = Self.categoryID
        content.userInfo = [Self.pathKey: item.snapshot.destPath]
        let request = UNNotificationRequest(identifier: "download-\(item.id)", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    func notifyFailed(_ item: DownloadItem) {
        guard isAvailable else { return }
        let content = UNMutableNotificationContent()
        content.title = "Download failed"
        let reason = item.snapshot.errorMessage.flatMap { $0.isEmpty ? nil : $0 }
        content.body = reason.map { "\(item.title) — \($0)" } ?? item.title
        content.sound = .default
        let request = UNNotificationRequest(identifier: "download-failed-\(item.id)", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    // MARK: UNUserNotificationCenterDelegate

    /// Tetap tampilkan banner saat aplikasi sedang di depan.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard let path = response.notification.request.content.userInfo[Self.pathKey] as? String else { return }
        let action = response.actionIdentifier
        await MainActor.run {
            let url = URL(fileURLWithPath: path)
            switch action {
            case Self.revealAction: FileActions.reveal(url)
            default: FileActions.open(url)
            }
        }
    }
}
