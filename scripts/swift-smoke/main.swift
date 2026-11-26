// Smoke test jembatan Swift <-> Rust: dikompilasi bersama binding UniFFI dan di-link ke
// libopendownloader_core.a. Dijalankan oleh scripts/smoke-swift-bridge.sh.
//
// Argumen: <url> <workdir> <ukuran_byte> <sha256>

import CryptoKit
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("FAIL: \(message)\n".utf8))
    exit(1)
}

let args = CommandLine.arguments
guard args.count == 5, let expectedSize = UInt64(args[3]) else {
    fail("pakai: smoke <url> <workdir> <ukuran> <sha256>")
}
let url = args[1]
let workdir = args[2]
let expectedSha = args[4]

func waitForTerminalState(_ engine: DownloadEngine, _ id: UInt64) -> DownloadSnapshot {
    let deadline = Date().addingTimeInterval(30)
    while Date() < deadline {
        guard let snap = try? engine.snapshot(id: id) else { fail("snapshot(\(id)) gagal") }
        switch snap.state {
        case .completed, .failed, .cancelled, .paused:
            return snap
        case .downloading:
            Thread.sleep(forTimeInterval: 0.01)
        }
    }
    fail("timeout menunggu unduhan #\(id)")
}

print("core version: \(coreVersion())")

let engine: DownloadEngine
do {
    engine = try DownloadEngine(
        dbPath: workdir + "/state.db",
        settings: EngineSettings(maxSegments: 4, minSegmentSizeBytes: 65536, maxRetries: 2)
    )
} catch {
    fail("DownloadEngine gagal dibuat: \(error)")
}

// Pemetaan error Rust -> Swift.
do {
    _ = try engine.addDownload(
        spec: DownloadSpec(url: url, destPath: "relative.bin", headers: [], expectedSha256: nil))
    fail("path relatif seharusnya ditolak")
} catch EngineError.InvalidRequest {
    print("ok: path relatif ditolak (InvalidRequest)")
} catch {
    fail("error salah untuk path relatif: \(error)")
}

do {
    _ = try engine.snapshot(id: 9999)
    fail("id tak dikenal seharusnya error")
} catch EngineError.UnknownDownload {
    print("ok: id tak dikenal (UnknownDownload)")
} catch {
    fail("error salah untuk id tak dikenal: \(error)")
}

// Unduhan bersegmen sungguhan dengan verifikasi SHA-256.
let dest = workdir + "/out.bin"
let id: UInt64
do {
    id = try engine.addDownload(
        spec: DownloadSpec(url: url, destPath: dest, headers: [], expectedSha256: expectedSha))
} catch {
    fail("addDownload gagal: \(error)")
}
let done = waitForTerminalState(engine, id)
guard done.state == .completed else { fail("status akhir \(done.state): \(done.errorMessage ?? "-")") }
guard done.totalBytes == expectedSize, done.downloadedBytes == expectedSize else {
    fail("ukuran salah: total=\(String(describing: done.totalBytes)) downloaded=\(done.downloadedBytes)")
}
guard let data = FileManager.default.contents(atPath: dest) else { fail("dest tidak terbaca") }
let actualSha = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
guard UInt64(data.count) == expectedSize, actualSha == expectedSha else {
    fail("isi berkas tidak cocok: \(data.count) byte, sha \(actualSha)")
}
print("ok: unduhan selesai, \(data.count) byte, SHA-256 cocok")

// Checksum salah harus berakhir Failed dan tidak meninggalkan berkas.
let badDest = workdir + "/bad.bin"
let badId = try engine.addDownload(
    spec: DownloadSpec(
        url: url, destPath: badDest, headers: [], expectedSha256: String(repeating: "0", count: 64)))
let bad = waitForTerminalState(engine, badId)
guard bad.state == .failed, bad.errorMessage?.lowercased().contains("checksum") == true else {
    fail("checksum salah seharusnya Failed, dapat \(bad.state): \(bad.errorMessage ?? "-")")
}
guard !FileManager.default.fileExists(atPath: badDest) else { fail("bad.bin tidak boleh ada") }
print("ok: checksum salah -> Failed, tanpa berkas")

guard engine.snapshots().count == 2 else { fail("snapshots() harus berisi 2 unduhan") }
print("SMOKE OK")
