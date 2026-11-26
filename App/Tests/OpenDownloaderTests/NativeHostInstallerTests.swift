import Foundation
import Testing

@testable import OpenDownloader

@Suite("NativeHostInstaller")
struct NativeHostInstallerTests {
    /// Folder "Application Support" palsu: tes tidak pernah menyentuh milik pengguna.
    private func makeSupport(browsers: [String] = ["Google/Chrome"]) throws -> URL {
        let support = FileManager.default.temporaryDirectory
            .appendingPathComponent("odl-host-\(UUID().uuidString)", isDirectory: true)
        for folder in browsers + ["Elsewhere"] {
            try FileManager.default.createDirectory(
                at: support.appendingPathComponent(folder), withIntermediateDirectories: true)
        }
        return support
    }

    private let hostBinary = URL(fileURLWithPath: "/bin/sh")

    private func manifest(_ support: URL, _ folder: String) throws -> [String: Any] {
        let url = support.appendingPathComponent("\(folder)/NativeMessagingHosts/com.opendownloader.chrome_host.json")
        return try #require(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test("only browsers that exist on this Mac are offered")
    func detection() throws {
        let support = try makeSupport(browsers: ["Google/Chrome", "BraveSoftware/Brave-Browser"])
        let installer = NativeHostInstaller(supportDirectory: support, hostBinary: hostBinary)
        #expect(installer.detectedBrowsers == [.chrome, .brave])
    }

    @Test("install writes the same manifest as scripts/install-native-host.sh for each detected browser")
    func install() throws {
        let support = try makeSupport(browsers: ["Google/Chrome", "Microsoft Edge"])
        let installer = NativeHostInstaller(supportDirectory: support, hostBinary: hostBinary)
        #expect(installer.status(of: .chrome) == .notInstalled)

        #expect(try installer.install() == [.chrome, .edge])

        for folder in ["Google/Chrome", "Microsoft Edge"] {
            let json = try manifest(support, folder)
            #expect(json["name"] as? String == "com.opendownloader.chrome_host")
            #expect(json["type"] as? String == "stdio")
            #expect(json["path"] as? String == "/bin/sh")
            #expect(json["allowed_origins"] as? [String] == ["chrome-extension://jolkcoggmnijojigdpimplhfplkiifno/"])
        }
        #expect(installer.status(of: .chrome) == .installed)
        #expect(!FileManager.default.fileExists(atPath: support.appendingPathComponent("Chromium").path))
    }

    @Test("a manifest pointing at another copy of the app is reported and replaced")
    func pointsElsewhere() throws {
        let support = try makeSupport()
        _ = try NativeHostInstaller(supportDirectory: support, hostBinary: URL(fileURLWithPath: "/bin/ls")).install()
        let installer = NativeHostInstaller(supportDirectory: support, hostBinary: hostBinary)
        #expect(installer.status(of: .chrome) == .pointsElsewhere("/bin/ls"))
        _ = try installer.install()
        #expect(installer.status(of: .chrome) == .installed)
    }

    @Test("running from a disk image or a translocated copy is refused, as is a missing host or no browser")
    func refusals() throws {
        let support = try makeSupport()
        for path in [
            "/Volumes/OpenDownloader/OpenDownloader.app/Contents/MacOS/opendownloader-host",
            "/private/var/folders/x/AppTranslocation/y/d/OpenDownloader.app/Contents/MacOS/opendownloader-host",
        ] {
            let installer = NativeHostInstaller(supportDirectory: support, hostBinary: URL(fileURLWithPath: path))
            #expect(throws: NativeHostInstaller.Failure.temporaryLocation) { try installer.install() }
        }
        let missing = NativeHostInstaller(supportDirectory: support, hostBinary: URL(fileURLWithPath: "/nonexistent/host"))
        #expect(throws: NativeHostInstaller.Failure.hostMissing) { try missing.install() }
        let noBrowser = NativeHostInstaller(supportDirectory: try makeSupport(browsers: []), hostBinary: hostBinary)
        #expect(throws: NativeHostInstaller.Failure.noBrowser) { try noBrowser.install() }
    }

    @Test("the extension ID matches the key in chrome-extension/manifest.json")
    func extensionID() throws {
        let manifest = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("chrome-extension/manifest.json")
        let json = try #require(JSONSerialization.jsonObject(with: Data(contentsOf: manifest)) as? [String: Any])
        let key = try #require((json["key"] as? String).flatMap { Data(base64Encoded: $0) })
        #expect(NativeHostInstaller.extensionID(forPublicKey: key) == NativeHostInstaller.extensionID)
    }
}
