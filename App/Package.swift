// swift-tools-version: 6.2
import Foundation
import PackageDescription

// libopendownloader_core.a dibangun oleh scripts/build-core.sh ke build/core/lib.
let coreLibDirectory = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()  // App/
    .deletingLastPathComponent()  // root repo
    .appendingPathComponent("build/core/lib")
    .path

let package = Package(
    name: "OpenDownloader",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "OpenDownloader", targets: ["OpenDownloader"]),
    ],
    targets: [
        // Header C hasil UniFFI sebagai modul `opendownloader_coreFFI`.
        .target(name: "opendownloader_coreFFI"),

        // Binding Swift hasil UniFFI (apa adanya, lihat scripts/sync-bridge.sh) dan link ke static library Rust.
        .target(
            name: "CoreBridge",
            dependencies: ["opendownloader_coreFFI"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags(["-L", coreLibDirectory]),
                .linkedLibrary("opendownloader_core"),
                // Dipakai rustls-platform-verifier dan deteksi proxy sistem di reqwest.
                .linkedFramework("Security"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),

        // Sistem desain Liquid Glass: SwiftUI murni, tidak tahu apa-apa soal engine.
        .target(name: "GlassUI"),

        .executableTarget(
            name: "OpenDownloader",
            dependencies: ["CoreBridge", "GlassUI"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),

        .testTarget(name: "GlassUITests", dependencies: ["GlassUI"]),
        .testTarget(
            name: "OpenDownloaderTests",
            dependencies: ["OpenDownloader", "CoreBridge", "GlassUI"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
    ]
)
