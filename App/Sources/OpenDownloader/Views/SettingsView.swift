import AppKit
import SwiftUI

struct SettingsView: View {
    let model: AppModel

    @AppStorage(AppSettings.maxConnectionsKey) private var maxConnections = AppSettings.defaultConnections
    @AppStorage(AppSettings.downloadsFolderKey) private var folderPath = ""
    @AppStorage(AppSettings.notificationsKey) private var notificationsEnabled = true
    @AppStorage(AppSettings.finishActionKey) private var finishActionRaw = FinishAction.none.rawValue
    @AppStorage(AppSettings.maxVideoHeightKey) private var maxVideoHeight = 0

    private var folderDisplay: String {
        folderPath.isEmpty ? AppSettings().downloadsFolder.path : folderPath
    }

    var body: some View {
        Form {
            Section("Downloads") {
                LabeledContent("Save to") {
                    HStack {
                        Text(folderDisplay)
                            .lineLimit(1)
                            .truncationMode(.head)
                            .foregroundStyle(.secondary)
                        Button("Choose…", action: chooseFolder)
                    }
                }
                Stepper(value: $maxConnections, in: AppSettings.connectionRange) {
                    Text("Connections per download: \(maxConnections)")
                }
                Picker("Maximum video quality", selection: $maxVideoHeight) {
                    ForEach(AppSettings.videoHeightChoices, id: \.self) { height in
                        Text(Self.qualityTitle(height)).tag(height)
                    }
                }
                Text("Applies to new downloads of web videos (YouTube and similar sites, HLS, DASH). Files are not affected.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Picker("When all downloads finish", selection: $finishActionRaw) {
                    ForEach(FinishAction.allCases) { action in
                        Text(action.title).tag(action.rawValue)
                    }
                }
                Text("You get a 60-second countdown that you can cancel. Shutting down asks for Automation permission the first time.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text("Connection changes apply the next time OpenDownloader is opened.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section("Browser Integration") {
                if let error = model.ipcError {
                    Label("Unavailable: \(error)", systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                } else {
                    Label("Listening for the browser extension", systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                }
                BrowserSetupView()
            }
            Section("Updates") {
                UpdateSettingsView(updates: model.updates)
            }
            Section("Notifications") {
                Toggle("Notify when a download finishes", isOn: $notificationsEnabled)
            }
        }
        .formStyle(.grouped)
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
        .onChange(of: folderPath) { _, _ in
            model.store?.downloadsFolder = AppSettings().downloadsFolder
        }
        .onChange(of: maxVideoHeight) { _, _ in
            model.store?.maxVideoHeight = AppSettings().maxVideoHeight
        }
    }

    static func qualityTitle(_ height: Int) -> LocalizedStringKey {
        switch height {
        case 0: "Best available"
        case 2160: "2160p (4K)"
        default: "\(height)p"
        }
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url {
            folderPath = url.path
        }
    }
}
