import AVFoundation
import CoreBridge
import Foundation

extension DownloadEngineProtocol {
    // Pengganti engine untuk pengujian tidak perlu menjalankan yt-dlp.
    nonisolated func inspectVideo(url: String, page: String, maxHeight: UInt32?, audio: AudioFormat?) async -> VideoPreview? {
        nil
    }
}

nonisolated struct WebVideoMetadata: Sendable {
    let duration: TimeInterval?
    let bytes: UInt64?
    let estimatedSize: Bool
    let sizeProfileHeight: UInt32?

    static func load(for video: WebVideoChoice) async -> Self {
        switch video.url.pathExtension.lowercased() {
        case "mp4", "m4v", "webm", "mov", "mkv", "ogv":
            async let duration = readDuration(for: video)
            async let bytes = readSize(for: video)
            return await Self(duration: duration, bytes: bytes, estimatedSize: false, sizeProfileHeight: nil)
        default:
            return Self(duration: nil, bytes: nil, estimatedSize: false, sizeProfileHeight: nil)
        }
    }

    private static func readDuration(for video: WebVideoChoice) async -> TimeInterval? {
        let asset = AVURLAsset(url: video.url, options: [AVURLAssetHTTPUserAgentKey: video.userAgent])
        return await withTaskCancellationHandler {
            guard let seconds = try? await asset.load(.duration).seconds, seconds.isFinite, seconds > 0 else {
                return nil
            }
            return seconds
        } onCancel: {
            asset.cancelLoading()
        }
    }

    private static func readSize(for video: WebVideoChoice) async -> UInt64? {
        var request = URLRequest(url: video.url, timeoutInterval: 8)
        request.httpMethod = "HEAD"
        request.setValue(video.userAgent, forHTTPHeaderField: "User-Agent")
        request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        guard let (_, response) = try? await URLSession.shared.data(for: request),
              let http = response as? HTTPURLResponse, http.statusCode == 200,
              http.mimeType != "text/html", http.expectedContentLength > 0 else {
            return nil
        }
        return UInt64(http.expectedContentLength)
    }
}
