import Foundation

/// Yang akan dihapus, untuk ditampilkan di dialog konfirmasi. Membuatnya tidak mengubah apa pun.
struct DeletionRequest: Identifiable, Equatable {
    let id = UUID()
    var downloadIDs: [UInt64]
    var scheduledIDs: [UUID] = []
    /// Unduhan selesai: berkasnya boleh dipertahankan atau dipindahkan ke Trash.
    var completed = 0
    /// Belum selesai (berjalan, dijeda, gagal): dibatalkan dan data parsialnya dibuang.
    var unfinished = 0
    /// Nama berkas kalau hanya satu unduhan yang dihapus.
    var singleName: String?

    var count: Int { downloadIDs.count + scheduledIDs.count }

    var title: String {
        if let singleName { return "Remove “\(singleName)” from the list?" }
        return count == 1 ? "Remove this scheduled download?" : "Remove \(count) downloads from the list?"
    }

    /// Akibat yang tidak bergantung pada pilihan berkas.
    var consequences: [String] {
        var lines: [String] = []
        if unfinished > 0 {
            lines.append(
                unfinished == 1
                    ? "1 unfinished download will be cancelled and its partial data discarded."
                    : "\(unfinished) unfinished downloads will be cancelled and their partial data discarded.")
        }
        if !scheduledIDs.isEmpty {
            lines.append(
                scheduledIDs.count == 1
                    ? "1 scheduled download will be removed."
                    : "\(scheduledIDs.count) scheduled downloads will be removed.")
        }
        return lines
    }
}
