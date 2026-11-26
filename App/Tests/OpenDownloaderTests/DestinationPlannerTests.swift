import Foundation
import Testing

@testable import OpenDownloader

@Suite("DestinationPlanner")
struct DestinationPlannerTests {
    private func name(_ url: String) -> String {
        DestinationPlanner.fileName(from: URL(string: url)!)
    }

    @Test("uses the last path component, decoded, without the query")
    func basic() {
        #expect(name("https://example.com/a/b/report%20v2.pdf?token=1#frag") == "report v2.pdf")
        #expect(name("https://example.com/a/b/") == "b")
    }

    @Test("falls back to a neutral name")
    func fallback() {
        #expect(name("https://example.com") == "download")
        #expect(name("https://example.com/") == "download")
    }

    @Test("path separators and traversal never survive")
    func traversal() {
        #expect(name("https://example.com/a%2Fb.txt") == "a_b.txt")
        let hostile = name("https://example.com/..%2F..%2Fetc%2Fpasswd")
        #expect(!hostile.contains("/"))
        #expect(!hostile.hasPrefix("."))
        #expect(name("https://example.com/..") == "download")
        #expect(name("https://example.com/.env") == "env")
    }

    @Test("control characters are dropped")
    func control() {
        #expect(name("https://example.com/a%00b%0A.txt") == "ab.txt")
    }

    @Test("very long names are shortened but keep their extension")
    func long() {
        let result = name("https://example.com/" + String(repeating: "a", count: 400) + ".mp4")
        #expect(result.utf8.count <= 200)
        #expect(result.hasSuffix(".mp4"))
    }

    @Test("HLS playlists are named as MP4 after the stream")
    func hlsNames() {
        #expect(name("https://cdn.x.com/v/clip.m3u8?t=1") == "clip.mp4")
        #expect(name("https://cdn.x.com/videos/abc123/index.m3u8") == "abc123.mp4")
        for generic in ["master", "playlist", "chunklist", "manifest", "INDEX"] {
            #expect(name("https://cdn.x.com/shows/episode-4/\(generic).m3u8") == "episode-4.mp4", "\(generic)")
        }
        #expect(name("https://example.com/index.m3u8") == "index.mp4")
        #expect(name("https://example.com/a/b.mp4") == "b.mp4", "bukan playlist: tidak berubah")
    }

    @Test("DASH manifests are named as MP4 after the stream")
    func dashNames() {
        #expect(name("https://cdn.x.com/v/clip.mpd?t=1") == "clip.mp4")
        #expect(name("https://cdn.x.com/videos/abc123/manifest.mpd") == "abc123.mp4")
        for generic in ["index", "master", "playlist", "manifest", "MANIFEST", "main"] {
            #expect(name("https://cdn.x.com/shows/episode-4/\(generic).mpd") == "episode-4.mp4", "\(generic)")
        }
        #expect(name("https://example.com/a/mpd.zip") == "mpd.zip", "bukan manifest: tidak berubah")
    }

    @Test("an unused name is kept as is")
    func unique() {
        let folder = URL(fileURLWithPath: "/tmp/d")
        #expect(DestinationPlanner.uniqueDestination(folder: folder, fileName: "a.txt", exists: { _ in false }).path == "/tmp/d/a.txt")
    }

    @Test("counters are inserted before the extension")
    func counters() {
        let folder = URL(fileURLWithPath: "/tmp/d")
        let taken: Set<String> = ["/tmp/d/a.txt", "/tmp/d/a (1).txt"]
        let result = DestinationPlanner.uniqueDestination(folder: folder, fileName: "a.txt", exists: { taken.contains($0.path) })
        #expect(result.path == "/tmp/d/a (2).txt")
    }

    @Test("names without an extension and tar archives are handled")
    func specialNames() {
        let folder = URL(fileURLWithPath: "/tmp/d")
        let plain = DestinationPlanner.uniqueDestination(folder: folder, fileName: "data", exists: { $0.path == "/tmp/d/data" })
        #expect(plain.path == "/tmp/d/data (1)")
        let tar = DestinationPlanner.uniqueDestination(folder: folder, fileName: "a.tar.gz", exists: { $0.path == "/tmp/d/a.tar.gz" })
        #expect(tar.path == "/tmp/d/a (1).tar.gz")
    }

    @Test("video site pages are named from the site and video id")
    func videoPages() {
        #expect(name("https://www.youtube.com/watch?v=jNQXAC9IVRw&list=PL1") == "youtube-jNQXAC9IVRw.mp4")
        #expect(name("https://www.youtube.com/shorts/abc123") == "youtube-abc123.mp4")
        #expect(name("https://youtu.be/jNQXAC9IVRw") == "youtu-jNQXAC9IVRw.mp4")
        #expect(name("https://www.instagram.com/reel/Cx1/") == "instagram-Cx1.mp4")
        #expect(name("https://www.youtube.com/@channel") == "@channel")
        #expect(name("https://www.youtube.com") == "download")
    }

    @Test("a file on a video site keeps its own name")
    func fileOnVideoSite() {
        #expect(name("https://www.youtube.com/doc/report.pdf") == "report.pdf")
    }

    @Test("audio only names video pages .m4a and leaves other URLs alone")
    func audioNames() {
        #expect(DestinationPlanner.fileName(from: URL(string: "https://youtu.be/abc")!, audio: .m4a) == "youtu-abc.m4a")
        #expect(DestinationPlanner.fileName(from: URL(string: "https://example.com/a.zip")!, audio: .mp3) == "a.zip")
        #expect(DestinationPlanner.fileName(from: URL(string: "https://youtu.be/abc")!, audio: .mp3) == "youtu-abc.mp3")
        #expect(DestinationPlanner.audioFileName("Clip.mp4", format: .m4a) == "Clip.m4a")
        #expect(DestinationPlanner.audioFileName("Clip", format: .mp3) == "Clip.mp3")
    }
}
