import CoreBridge

/// Peringatan sebelum aplikasi ditutup selagi ada unduhan yang berjalan. `nil` kalau tidak ada:
/// yang dijeda atau gagal tersimpan dan muncul lagi seperti semula.
struct QuitPrompt: Equatable {
    let title: String
    let message: String

    /// `isAutomatic`: ditutup oleh aksi "setelah selesai" atau karena Mac dimatikan. Tidak pernah
    /// ditahan, karena unduhannya tersimpan dan mungkin tidak ada orang di depan Mac.
    init?(snapshots: [DownloadSnapshot], isAutomatic: Bool) {
        let running = snapshots.filter { $0.state == .downloading }
        guard !running.isEmpty, !isAutomatic else { return nil }
        let count = running.count
        title = count == 1 ? "Quit with 1 download in progress?" : "Quit with \(count) downloads in progress?"
        let kept = count == 1
            ? "It pauses and stays in the list, so you can resume it the next time you open OpenDownloader."
            : "They pause and stay in the list, so you can resume them the next time you open OpenDownloader."
        let restarting = running.filter { $0.resumable == false }.count
        message = switch restarting {
        case 0: kept
        case count: kept + (count == 1 ? " It will start over from the beginning." : " They will start over from the beginning.")
        default: kept + " \(restarting) of them will start over from the beginning."
        }
    }
}
