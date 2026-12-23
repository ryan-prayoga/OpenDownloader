import Foundation

/// Menahan Mac supaya tidak tidur sendiri selama ada unduhan yang berjalan. Layar tetap boleh mati,
/// dan menutup laptop atau memilih Sleep tetap menidurkannya.
final class KeepAwake {
    private let begin: () -> any NSObjectProtocol
    private let end: (any NSObjectProtocol) -> Void
    private var activity: (any NSObjectProtocol)?

    init(
        begin: @escaping () -> any NSObjectProtocol = {
            ProcessInfo.processInfo.beginActivity(options: .userInitiated, reason: "Downloading files")
        },
        end: @escaping (any NSObjectProtocol) -> Void = { ProcessInfo.processInfo.endActivity($0) }
    ) {
        self.begin = begin
        self.end = end
    }

    /// Panggil setiap sinkronisasi; hanya bertindak kalau keadaannya berubah.
    func update(isDownloading: Bool) {
        if isDownloading, activity == nil {
            activity = begin()
        } else if !isDownloading, let activity {
            end(activity)
            self.activity = nil
        }
    }
}
