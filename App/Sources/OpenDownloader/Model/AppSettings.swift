import Foundation

/// Pengaturan pengguna di `UserDefaults`. Dibaca saat dibutuhkan; jumlah koneksi hanya berlaku
/// untuk engine yang dibuat setelahnya (saat aplikasi dibuka).
struct AppSettings {
    static let maxConnectionsKey = "maxConnections"
    static let downloadsFolderKey = "downloadsFolderPath"
    static let notificationsKey = "notificationsEnabled"
    static let finishActionKey = "finishAction"
    static let maxVideoHeightKey = "maxVideoHeight"
    static let automaticUpdateChecksKey = "automaticUpdateChecks"
    static let showCompletionWindowKey = "showCompletionWindow"
    static let sortIntoCategoryFoldersKey = "sortIntoCategoryFolders"

    static let defaultConnections = 8
    static let connectionRange = 1...32

    /// Tinggi maksimum video yang ditawarkan di Settings (piksel); 0 = terbaik yang tersedia.
    static let videoHeightChoices = [0, 2160, 1440, 1080, 720, 480, 360]

    var defaults: UserDefaults = .standard

    /// Batas tinggi video untuk unduhan baru (stream HLS/DASH dan situs video). `nil` = terbaik.
    /// Nilai tersimpan yang bukan salah satu pilihan dianggap tidak ada.
    var maxVideoHeight: UInt32? {
        let stored = defaults.integer(forKey: Self.maxVideoHeightKey)
        return stored > 0 && Self.videoHeightChoices.contains(stored) ? UInt32(stored) : nil
    }

    /// 8 kalau belum diatur (atau 0), selain itu dibatasi ke 1...32.
    var maxConnections: Int {
        let stored = defaults.integer(forKey: Self.maxConnectionsKey)
        guard stored != 0 else { return Self.defaultConnections }
        return min(max(stored, Self.connectionRange.lowerBound), Self.connectionRange.upperBound)
    }

    var notificationsEnabled: Bool {
        defaults.object(forKey: Self.notificationsKey) as? Bool ?? true
    }

    /// Bawaan untuk "tampilkan jendela saat unduhan selesai"; bisa diubah per unduhan.
    var showCompletionWindow: Bool {
        defaults.object(forKey: Self.showCompletionWindowKey) as? Bool ?? true
    }

    /// Simpan tiap unduhan ke folder kategorinya (Video, Audio, ...) di dalam folder unduhan.
    var sortIntoCategoryFolders: Bool {
        defaults.object(forKey: Self.sortIntoCategoryFoldersKey) as? Bool ?? true
    }

    var automaticUpdateChecks: Bool {
        defaults.object(forKey: Self.automaticUpdateChecksKey) as? Bool ?? true
    }

    var finishAction: FinishAction {
        defaults.string(forKey: Self.finishActionKey).flatMap(FinishAction.init(rawValue:)) ?? .none
    }

    /// Folder pilihan pengguna kalau masih ada, kalau tidak folder Downloads.
    var downloadsFolder: URL {
        if let path = defaults.string(forKey: Self.downloadsFolderKey) {
            var isDirectory: ObjCBool = false
            if FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory), isDirectory.boolValue {
                return URL(fileURLWithPath: path, isDirectory: true)
            }
        }
        return FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Downloads")
    }
}
