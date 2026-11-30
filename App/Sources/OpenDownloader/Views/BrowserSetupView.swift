import AppKit
import Combine
import SwiftUI

/// Status pemasangan per browser. Bukan `@State`: lihat `GlassUI/HoverState.swift`.
private final class BrowserSetupState: ObservableObject {
    @Published var rows: [(browser: NativeHostInstaller.Browser, status: NativeHostInstaller.Status)] = []
    @Published var message = ""
    let installer = NativeHostInstaller.current

    func reload() {
        rows = installer.detectedBrowsers.map { ($0, installer.status(of: $0)) }
    }

    func install() {
        do {
            let names = try installer.install().map(\.name).joined(separator: ", ")
            message = "Connected: \(names). Restart the browser if the extension was already open."
        } catch {
            message = error.localizedDescription
        }
        reload()
    }
}

/// Bagian Settings untuk menyambungkan extension ke aplikasi.
struct BrowserSetupView: View {
    @StateObject private var state = BrowserSetupState()

    var body: some View {
        Group {
            ForEach(state.rows, id: \.browser) { row in
                LabeledContent(row.browser.name) { label(row.status) }
            }
            // Tombol dan petunjuknya satu baris, seperti opsi lain dengan keterangannya.
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Button("Set Up Browser Connection") { state.install() }
                    Button("Get the Extension…") { NSWorkspace.shared.open(UpdateChecker.releasesPage) }
                }
                Text(
                    state.message.isEmpty
                        ? "1. Download the extension zip from the releases page and unzip it. 2. In your browser's extensions page, turn on Developer mode and choose Load unpacked. 3. Click Set Up Browser Connection."
                        : state.message
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
        }
        .onAppear { state.reload() }
    }

    @ViewBuilder
    private func label(_ status: NativeHostInstaller.Status) -> some View {
        switch status {
        case .installed:
            Text("Connected").foregroundStyle(.green)
        case .pointsElsewhere(let path):
            Text("Uses another copy").foregroundStyle(.orange).help(path)
        case .notInstalled:
            Text("Not set up").foregroundStyle(.secondary)
        }
    }
}
