import SwiftUI

@main
struct OpenDownloaderApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    private let model = AppModel()

    var body: some Scene {
        Window("OpenDownloader", id: "main") {
            RootView(model: model)
        }
        .defaultSize(width: 1100, height: 700)
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") {
                    Task { await UpdateSettingsView.checkAndReport(model.updates) }
                }
            }
            CommandGroup(replacing: .newItem) {
                Button("Add Download…") {
                    model.ui.showAddSheet = true
                    NSApplication.shared.activate()
                }
                .keyboardShortcut("n")
            }
        }

        WindowGroup("Download", id: DownloadWindowPresenter.sceneID, for: DownloadWindowRef.self) { $ref in
            DownloadWindowView(model: model, downloadID: ref?.liveDownloadID)
        }
        .windowResizability(.contentSize)
        .defaultPosition(.center)
        .commandsRemoved()

        MenuBarExtra {
            MenuBarPopoverView(model: model)
        } label: {
            MenuBarLabel(model: model)
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView(model: model)
        }
    }
}

private struct RootView: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Group {
            if let store = model.store {
                MainView(store: store, finish: model.finish, ui: model.ui, updates: model.updates)
            } else {
                ContentUnavailableView(
                    "Can't start the download engine", systemImage: "exclamationmark.triangle",
                    description: Text(model.startupError ?? "Unknown error"))
            }
        }
        .frame(minWidth: 900, minHeight: 560)
        .background(WindowConfigurator())
        .onAppear {
            model.downloadWindows.openWindow = { [openWindow] ref in
                openWindow(id: DownloadWindowPresenter.sceneID, value: ref)
            }
        }
    }
}
