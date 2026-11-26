import AppKit
import GlassUI
import SwiftUI

/// Bagian Settings untuk pemeriksaan versi baru.
struct UpdateSettingsView: View {
    let updates: UpdateChecker
    @AppStorage(AppSettings.automaticUpdateChecksKey) private var automatic = true

    var body: some View {
        LabeledContent("Version \(updates.currentVersion)") {
            HStack {
                Text(Self.summary(updates.state)).foregroundStyle(.secondary)
                if let update = updates.availableUpdate {
                    Button("Download…") { NSWorkspace.shared.open(update.page) }
                }
                Button("Check Now") { Task { await updates.check() } }
                    .disabled(updates.state == .checking)
            }
        }
        Toggle("Check for updates automatically", isOn: $automatic)
        Text("Asks GitHub for the latest release at most once a day. Nothing is downloaded or installed for you.")
            .font(.caption)
            .foregroundStyle(.secondary)
    }

    static func summary(_ state: UpdateChecker.State) -> String {
        switch state {
        case .idle: ""
        case .checking: "Checking…"
        case .upToDate: "Up to date"
        case .noRelease: "No release published yet"
        case .failed: "Could not check"
        case .available(let update): "Version \(update.version) is available"
        }
    }

    /// Hasil "Check for Updates…" dari menu aplikasi.
    static func checkAndReport(_ updates: UpdateChecker) async {
        await updates.check()
        let alert = NSAlert()
        alert.messageText = summary(updates.state)
        if let update = updates.availableUpdate {
            alert.informativeText = "You have version \(updates.currentVersion). Download the new version from GitHub, then replace the app."
            alert.addButton(withTitle: "Download…")
            alert.addButton(withTitle: "Later")
            if alert.runModal() == .alertFirstButtonReturn { NSWorkspace.shared.open(update.page) }
        } else {
            if updates.state == .failed { alert.informativeText = "Check your internet connection and try again." }
            alert.runModal()
        }
    }
}

/// Pemberitahuan di atas daftar unduhan saat ada versi baru.
struct UpdateBanner: View {
    let updates: UpdateChecker
    let update: AvailableUpdate

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "arrow.down.app").font(.title3)
            Text("OpenDownloader \(update.version) is available")
            Spacer()
            Button("Later") { updates.bannerDismissed = true }
            Button("Download…") { NSWorkspace.shared.open(update.page) }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .glassSurface(in: Capsule(), tint: .accentColor)
        .accessibilityElement(children: .contain)
    }
}
