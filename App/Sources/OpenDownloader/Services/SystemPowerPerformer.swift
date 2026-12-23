import AppKit

/// Aksi daya sungguhan. Sleep memakai `pmset sleepnow` (tanpa izin khusus); shut down memakai
/// System Events dan memicu permintaan izin Automation saat pertama kali.
struct SystemPowerPerformer: PowerActionPerformer {
    func perform(_ action: FinishAction) {
        switch action {
        case .none:
            break
        case .sleep:
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/pmset")
            process.arguments = ["sleepnow"]
            try? process.run()
        case .shutDown:
            NSAppleScript(source: "tell application \"System Events\" to shut down")?.executeAndReturnError(nil)
        case .quit:
            AppDelegate.isQuittingAutomatically = true
            NSApplication.shared.terminate(nil)
            AppDelegate.isQuittingAutomatically = false // hanya sampai sini kalau dibatalkan
        }
    }
}
