import CoreBridge

/// Peringatan sebelum aplikasi ditutup: daftar unduhan yang belum selesai tidak disimpan.
/// `nil` kalau tidak ada yang hilang.
struct QuitPrompt: Equatable {
    let title: String
    let message: String

    /// `isAutomatic`: ditutup oleh aksi "setelah selesai" atau karena Mac dimatikan. Unduhan yang gagal
    /// tidak boleh menahannya, karena tidak ada lagi yang berjalan dan mungkin tidak ada orang di depan Mac.
    init?(states: [DownloadState], isAutomatic: Bool) {
        let pending = states.filter { $0 == .downloading || $0 == .paused }.count
        let failed = states.filter { $0 == .failed }.count
        guard pending > 0 || (failed > 0 && !isAutomatic) else { return nil }
        let count = pending + failed
        title = count == 1 ? "Quit with 1 unfinished download?" : "Quit with \(count) unfinished downloads?"
        message =
            "Unfinished downloads stop and are removed from the list. "
            + "To continue one later, add its link again. Completed and scheduled downloads are kept."
    }
}
