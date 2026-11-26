import Foundation
import Testing

@testable import OpenDownloader

@Suite("AppSettings")
struct AppSettingsTests {
    /// UserDefaults terisolasi per tes supaya tidak menyentuh pengaturan pengguna.
    private func makeSettings() -> (AppSettings, UserDefaults) {
        let name = "odl-test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return (AppSettings(defaults: defaults), defaults)
    }

    @Test("defaults")
    func defaultValues() {
        let (settings, _) = makeSettings()
        #expect(settings.maxConnections == 8)
        #expect(settings.notificationsEnabled)
        #expect(settings.downloadsFolder.lastPathComponent == "Downloads")
    }

    @Test("connection count is clamped to 1...32", arguments: [(-5, 1), (0, 8), (1, 1), (16, 16), (32, 32), (500, 32)])
    func clamping(stored: Int, expected: Int) {
        let (settings, defaults) = makeSettings()
        defaults.set(stored, forKey: AppSettings.maxConnectionsKey)
        #expect(settings.maxConnections == expected)
    }

    @Test("a saved folder is used when it exists, the Downloads folder otherwise")
    func folder() {
        let (settings, defaults) = makeSettings()
        defaults.set(NSTemporaryDirectory(), forKey: AppSettings.downloadsFolderKey)
        #expect(settings.downloadsFolder.standardizedFileURL.path == URL(fileURLWithPath: NSTemporaryDirectory()).standardizedFileURL.path)

        defaults.set("/definitely/not/a/folder", forKey: AppSettings.downloadsFolderKey)
        #expect(settings.downloadsFolder.lastPathComponent == "Downloads")
    }

    @Test("notifications can be turned off")
    func notifications() {
        let (settings, defaults) = makeSettings()
        defaults.set(false, forKey: AppSettings.notificationsKey)
        #expect(!settings.notificationsEnabled)
    }

    @Test("video quality cap: unset and unknown values mean best, offered heights are used",
        arguments: [(0, nil), (-720, nil), (999, nil), (1080, 1080), (360, 360), (2160, 2160)] as [(Int, UInt32?)])
    func videoHeight(stored: Int, expected: UInt32?) {
        let (settings, defaults) = makeSettings()
        defaults.set(stored, forKey: AppSettings.maxVideoHeightKey)
        #expect(settings.maxVideoHeight == expected)
    }

    @Test("video quality defaults to best when never set")
    func videoHeightDefault() {
        let (settings, _) = makeSettings()
        #expect(settings.maxVideoHeight == nil)
    }
}
