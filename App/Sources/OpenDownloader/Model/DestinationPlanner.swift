import CoreBridge
import Foundation

/// Menentukan nama dan lokasi berkas tujuan dari URL, dengan pembersihan nama yang ketat
/// karena URL berasal dari luar (browser, drag and drop, clipboard).
enum DestinationPlanner {
    static let maxFileNameBytes = 200
    private static let fallbackName = "download"

    /// Nama playlist/manifest yang tidak menjelaskan isinya; nama folder induknya dipakai sebagai gantinya.
    private static let genericPlaylistNames: Set<String> = ["index", "master", "playlist", "chunklist", "manifest", "main"]

    /// Ekstensi manifest stream (HLS dan DASH); hasil unduhannya selalu video MP4.
    private static let streamManifestExtensions = [".m3u8", ".mpd"]

    static func fileName(from url: URL, audio: AudioFormat? = nil) -> String {
        // Halaman situs video (YouTube dll.) diunduh yt-dlp; judulnya baru diketahui saat berjalan,
        // jadi berkas dinamai dari situs dan ID videonya. Daftar situs hidup di core (satu sumber).
        if isPageUrl(url: url.absoluteString) {
            let name = pageFileName(from: url)
            return audio.map { audioFileName(name, format: $0) } ?? name
        }
        let components = url.pathComponents.filter { $0 != "/" }
        let last = components.last ?? ""
        guard let manifestExtension = streamManifestExtensions.first(where: { last.lowercased().hasSuffix($0) }) else {
            return sanitize(last)
        }

        // Manifest HLS/DASH: hasilnya video MP4, dinamai dari streamnya.
        let stem = String(last.dropLast(manifestExtension.count))
        let parent = components.dropLast().last
        let base = (genericPlaylistNames.contains(stem.lowercased()) ? parent : nil) ?? stem
        return sanitize(base) + ".mp4"
    }

    /// Nama yang sama dengan ekstensi audio: `youtube-x.mp4` menjadi `youtube-x.m4a` atau `.mp3`.
    static func audioFileName(_ name: String, format: AudioFormat) -> String {
        let ext = format == .mp3 ? "mp3" : "m4a"
        return sanitize(((name as NSString).deletingPathExtension)) + "." + ext
    }

    /// `youtube-jNQXAC9IVRw.mp4`; tanpa ID yang bisa dikenali menjadi `youtube video.mp4`.
    static func pageFileName(from url: URL) -> String {
        let labels = (url.host ?? "").lowercased().split(separator: ".")
        let site = labels.count >= 2 ? String(labels[labels.count - 2]) : (labels.first.map(String.init) ?? "web")
        let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
        let id = query?.first { $0.name == "v" }?.value
            ?? url.pathComponents.filter { $0 != "/" }.last
        guard let id, !id.isEmpty, id != "watch" else { return sanitize("\(site) video") + ".mp4" }
        return sanitize("\(site)-\(id)") + ".mp4"
    }

    static func sanitize(_ raw: String) -> String {
        var scalars = String.UnicodeScalarView()
        for scalar in raw.unicodeScalars where !scalar.properties.generalCategory.isControl {
            scalars.append(scalar == "/" || scalar == ":" ? "_" : scalar)
        }
        var name = String(scalars).trimmingCharacters(in: .whitespacesAndNewlines)
        // Nama berawalan titik menjadi berkas tersembunyi, dan ".." adalah traversal.
        while name.hasPrefix(".") { name.removeFirst() }
        name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return fallbackName }
        return truncated(name)
    }

    private static func truncated(_ name: String) -> String {
        guard name.utf8.count > maxFileNameBytes else { return name }
        let ext = (name as NSString).pathExtension
        let suffix = (!ext.isEmpty && ext.utf8.count <= 16) ? "." + ext : ""
        var stem = String((name as NSString).deletingPathExtension)
        while (stem + suffix).utf8.count > maxFileNameBytes, !stem.isEmpty { stem.removeLast() }
        return stem + suffix
    }

    /// Nama bebas di `folder`: `a.txt`, lalu `a (1).txt`, `a (2).txt`, dst. Arsip `.tar.*` tetap utuh.
    static func uniqueDestination(folder: URL, fileName: String, exists: (URL) -> Bool) -> URL {
        let first = folder.appendingPathComponent(fileName)
        guard exists(first) else { return first }

        let ns = fileName as NSString
        var stem = ns.deletingPathExtension
        var ext = ns.pathExtension
        if stem.lowercased().hasSuffix(".tar") {
            stem.removeLast(4)
            ext = "tar." + ext
        }
        let suffix = ext.isEmpty ? "" : "." + ext

        for counter in 1...9_999 {
            let candidate = folder.appendingPathComponent("\(stem) (\(counter))\(suffix)")
            if !exists(candidate) { return candidate }
        }
        return folder.appendingPathComponent("\(stem) (\(UUID().uuidString))\(suffix)")
    }
}

extension Unicode.GeneralCategory {
    fileprivate var isControl: Bool { self == .control }
}
