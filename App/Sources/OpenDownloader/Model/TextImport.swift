import Foundation

/// Membaca berkas teks berisi daftar tautan (satu per baris) dengan batas ukuran.
enum TextImport {
    enum ImportError: Error, Equatable {
        case tooLarge(limit: Int)
    }

    /// Membaca paling banyak `maxBytes`; berkas lebih besar ditolak. UTF-8 yang rusak diganti
    /// karakter pengganti, jadi tautan di sekitarnya tetap terbaca.
    static func read(_ url: URL, maxBytes: Int) throws -> String {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        // Membaca satu byte lebih untuk mendeteksi berkas yang melebihi batas tanpa memuatnya utuh.
        let data = try handle.read(upToCount: maxBytes + 1) ?? Data()
        guard data.count <= maxBytes else { throw ImportError.tooLarge(limit: maxBytes) }
        return String(decoding: data, as: UTF8.self)
    }
}
