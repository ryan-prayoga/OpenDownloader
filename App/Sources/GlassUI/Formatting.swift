import Foundation

/// Format teks untuk UI: ukuran, kecepatan, durasi, persentase. Fungsi murni.
public enum Formatting {
    /// Satuan desimal seperti Finder ("1.5 MB"), mengikuti `locale`.
    public static func bytes(_ value: UInt64, locale: Locale = .current) -> String {
        let style = ByteCountFormatStyle(
            style: .file, allowedUnits: .all, spellsOutZero: false,
            includesActualByteCount: false, locale: locale)
        return style.format(Int64(clamping: value))
    }

    /// "38.4 MB/s", atau "—" saat tidak ada aliran data.
    public static func speed(_ bytesPerSecond: UInt64, locale: Locale = .current) -> String {
        guard bytesPerSecond > 0 else { return "—" }
        return "\(bytes(bytesPerSecond, locale: locale))/s"
    }

    /// `HH:MM:SS` (detik dibulatkan ke bawah). Di atas 99:59:59 ditulis ">99:59:59".
    public static func duration(seconds: TimeInterval) -> String {
        guard !seconds.isNaN else { return "00:00:00" }
        if seconds >= 360_000 { return ">99:59:59" }
        let whole = Int(max(0, seconds))
        return String(format: "%02d:%02d:%02d", whole / 3600, (whole % 3600) / 60, whole % 60)
    }

    /// Sisa waktu, dibulatkan ke atas ke detik. `nil` kalau masih ada sisa tetapi kecepatan 0.
    public static func eta(remainingBytes: UInt64, bytesPerSecond: UInt64) -> String? {
        if remainingBytes == 0 { return duration(seconds: 0) }
        guard bytesPerSecond > 0 else { return nil }
        return duration(seconds: (Double(remainingBytes) / Double(bytesPerSecond)).rounded(.up))
    }

    /// 0...1, atau `nil` kalau total tidak diketahui.
    public static func fraction(downloaded: UInt64, total: UInt64?) -> Double? {
        guard let total, total > 0 else { return nil }
        return min(1, Double(downloaded) / Double(total))
    }

    /// Persentase dibulatkan ke bawah, sehingga "100%" hanya muncul saat benar-benar penuh.
    public static func percent(fraction: Double) -> String {
        let clamped = fraction.isNaN ? 0 : min(max(fraction, 0), 1)
        return "\(Int((clamped * 100 + 1e-9).rounded(.down)))%"
    }
}
