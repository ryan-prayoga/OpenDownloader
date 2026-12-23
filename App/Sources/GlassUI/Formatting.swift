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

    /// Perkiraan yang enak dibaca: "32 sec", "4 min", "1 hr 5 min", "2 days". Satuan kecil dibuang
    /// karena perkiraannya tidak seteliti itu.
    public static func roughDuration(seconds: TimeInterval) -> String {
        guard !seconds.isNaN else { return "0 sec" }
        if seconds >= 100 * 86_400 { return "over 99 days" }
        let whole = Int(max(0, seconds))
        let (hours, minutes) = (whole / 3600, (whole % 3600) / 60)
        switch whole {
        case ..<60: return "\(whole) sec"
        case ..<3600: return "\(minutes) min"
        case ..<86_400: return minutes == 0 ? "\(hours) hr" : "\(hours) hr \(minutes) min"
        default: return hours / 24 == 1 ? "1 day" : "\(hours / 24) days"
        }
    }

    /// Sisa waktu seperti `roughDuration`. `nil` kalau masih ada sisa tetapi kecepatan 0.
    public static func eta(remainingBytes: UInt64, bytesPerSecond: UInt64) -> String? {
        if remainingBytes == 0 { return roughDuration(seconds: 0) }
        guard bytesPerSecond > 0 else { return nil }
        return roughDuration(seconds: (Double(remainingBytes) / Double(bytesPerSecond)).rounded(.up))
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
