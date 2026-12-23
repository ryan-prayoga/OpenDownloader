import GlassUI
import SwiftUI

struct SidebarView: View {
    let store: DownloadStore

    private var selection: Binding<SidebarSelection?> {
        Binding(
            get: { store.selection },
            set: { if let value = $0 { store.selection = value } })
    }

    var body: some View {
        List(selection: selection) {
            Section("Library") {
                row(.all, "All Downloads", "tray.full")
                row(.downloading, "Downloading", "arrow.down.circle")
                row(.completed, "Completed", "checkmark.circle")
                row(.paused, "Paused", "pause.circle")
                row(.failed, "Failed", "exclamationmark.triangle")
            }
            Section("Categories") {
                ForEach(DownloadCategory.allCases) { category in
                    row(.category(category), LocalizedStringKey(category.title), category.symbolName)
                }
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            SettingsLink {
                Label("Settings", systemImage: "gearshape")
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(GlassToolbarButtonStyle())
            .padding(8)
        }
    }

    private func row(_ value: SidebarSelection, _ title: LocalizedStringKey, _ symbol: String) -> some View {
        Label(title, systemImage: symbol)
            .badge(store.count(for: value))
            .tag(value)
    }
}
