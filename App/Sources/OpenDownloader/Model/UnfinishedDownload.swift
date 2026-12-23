import CoreBridge
import Foundation

/// Unduhan yang belum selesai, disimpan supaya muncul lagi setelah aplikasi dibuka ulang.
struct UnfinishedDownload: Codable, Equatable {
    private enum Audio: String, Codable { case m4a, mp3 }

    let url: String
    let path: String
    /// Tanpa `Cookie`: sesi login tidak ditulis ke disk. Situs yang membutuhkannya akan menolak saat
    /// dilanjutkan, dan pesannya meminta mengunduh lagi dari browser.
    private let headers: [String: String]
    private let maxHeight: UInt32?
    private let audio: Audio?
    let totalBytes: UInt64?
    /// Hanya acuan; engine memakai catatannya sendiri kalau ada.
    var downloadedBytes: UInt64
    let resumable: Bool?
    /// Terisi kalau gagal; selain itu unduhan muncul lagi dalam keadaan dijeda.
    let error: String?
    /// Pilihan khusus "Show this window when the download completes".
    let showsCompletionWindow: Bool?

    init(spec: DownloadSpec, snapshot: DownloadSnapshot, showsCompletionWindow: Bool?) {
        url = spec.url
        path = spec.destPath
        headers = Dictionary(
            spec.headers.filter { $0.name.caseInsensitiveCompare("Cookie") != .orderedSame }
                .map { ($0.name, $0.value) },
            uniquingKeysWith: { _, last in last })
        maxHeight = spec.maxHeight
        audio = switch spec.audioFormat {
        case .m4a: .m4a
        case .mp3: .mp3
        case nil: nil
        }
        totalBytes = snapshot.totalBytes
        downloadedBytes = snapshot.downloadedBytes
        resumable = snapshot.resumable
        error = snapshot.state == .failed ? snapshot.errorMessage ?? "The download failed" : nil
        self.showsCompletionWindow = showsCompletionWindow
    }

    var spec: DownloadSpec {
        let audioFormat: AudioFormat? = switch audio {
        case .m4a: .m4a
        case .mp3: .mp3
        case nil: nil
        }
        return DownloadSpec(
            url: url, destPath: path,
            headers: headers.sorted { $0.key < $1.key }.map { HeaderField(name: $0.key, value: $0.value) },
            expectedSha256: nil, maxHeight: maxHeight, audioFormat: audioFormat)
    }
}
